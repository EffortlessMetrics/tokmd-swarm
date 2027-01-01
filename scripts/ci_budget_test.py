"""Real child process deadline/cancellation and production phase budget tests."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import signal
import shutil
import shlex
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

import ci_budget

ROOT = Path(__file__).resolve().parents[1]
BUDGET = ROOT / 'scripts/ci_budget.py'


class BudgetTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)

    def env(self, seconds):
        return dict(os.environ, CI_BUDGET_MONO_NS=str(time.monotonic_ns() + int(seconds * 1e9)))

    def command(self, marker, code):
        return [sys.executable, str(BUDGET), 'run', '--marker', str(self.root / marker),
                '--grace-seconds', '0.08', '--reserve-seconds', '0.1', '--', sys.executable, '-c', code]

    def test_mutation_installs_only_after_the_scope_selects_work(self):
        from ci_workflow_admission_test import jobs
        source = (ROOT / '.github/workflows/ci.yml').read_text()
        job = dict(jobs(source))['mutation']
        steps = job.split('\n      - ')
        scope, = [i for i, step in enumerate(steps) if 'id: changed\n' in step]
        install, = [i for i, step in enumerate(steps) if 'cargo install cargo-mutants ' in step]
        run, = [i for i, step in enumerate(steps) if step.startswith('name: Mutation Testing\n')]
        self.assertIn('cargo xtask mutation-scope', steps[scope])
        self.assertLess(scope, install - 1)
        self.assertLess(install, run)
        # Both the fresh allowance and its action must follow the Rust count.
        for index in (install, run):
            allocation, action = steps[index - 1:index + 1]
            phase, = [line.split(': ')[1] for line in allocation.splitlines()
                      if line.strip().startswith('id: phase_budget_')]
            for step, needed in [(allocation, 'job_budget'), (action, phase)]:
                gate, = [line.strip() for line in step.splitlines() if line.strip().startswith('if:')]
                self.assertEqual(gate, "if: ${{ (steps.changed.outputs.count != '0') && "
                                 "steps." + needed + ".outcome == 'success' }}")
            self.assertIn(f'fromJSON(steps.{phase}.outputs.minutes', action)

    def test_mutation_preparation_and_upload_leave_time_for_finalization(self):
        from ci_workflow_admission_test import jobs
        source = (ROOT / '.github/workflows/ci.yml').read_text()
        job = dict(jobs(source))['mutation']
        # Native timeouts are whole minutes. Reject a phase that cannot fit
        # one minute before its reserve. Keep phase 5 on its command timer.
        for phase, reserve in [(2, 90), (3, 90), (4, 90), (8, 15)]:
            step = job.split(f'id: phase_budget_{phase}\n', 1)[1].split('\n      - ', 1)[0]
            command = shlex.split(step.split('run: ', 1)[1].splitlines()[0])
            self.assertEqual(command, ['python', 'scripts/ci_budget.py', 'allowance',
                                       '--reserve-seconds', str(reserve), '--max-minutes', '20'])
            for left, minutes in [(55, 0), (65, 1), (125, 2)]:
                with self.subTest(phase=phase, seconds=left + reserve):
                    output = self.root / f'{phase}-{left}.txt'
                    env = dict(self.env(left + reserve), GITHUB_OUTPUT=str(output))
                    run = subprocess.run([sys.executable, *command[1:]], cwd=ROOT,
                                         env=env, capture_output=True, timeout=5)
                    if minutes:
                        self.assertEqual(run.returncode, 0, run.stderr)
                        self.assertEqual(output.read_text(), f'minutes={minutes}\n')
                    else:
                        self.assertEqual(run.returncode, 124, run.stderr)
                        self.assertFalse(output.exists())

    def test_mutation_failure_keeps_time_for_the_report_and_preserves_the_exit(self):
        from ci_qualification_test import step_script
        from ci_workflow_admission_test import jobs
        source = (ROOT / '.github/workflows/ci.yml').read_text()
        job = dict(jobs(source))['mutation']
        step = job.split('      - name: Mutation Testing\n', 1)[1].split('\n      - ', 1)[0]
        self.assertIn('        shell: python3 scripts/ci_budget.py run ', step)
        shell = step.split('        shell: ', 1)[1].splitlines()[0]
        marker = 'target/mutation/command-budget'
        self.assertIn(f'--marker {marker} --reserve-seconds 90 -- ', shell)
        upload = job.split('      - name: Upload mutants report\n', 1)[1].split('\n      - ', 1)[0]
        self.assertIn('always()', upload)
        self.assertIn(marker + '.json', upload.split('path: |', 1)[1].split())
        # Use the production loop. A failed summary must not hide a survivor.
        for seconds, code, reason in [(80, 124, 'budget_exhausted'), (180, 2, 'source_failed')]:
            with self.subTest(seconds=seconds):
                root = self.root / str(seconds)
                (root / 'scripts').mkdir(parents=True)
                shutil.copyfile(BUDGET, root / 'scripts/ci_budget.py')
                script = root / 'mutation step.sh'
                body = step_script(source, 'Mutation Testing')
                script.write_text(body.replace('${{ steps.changed.outputs.count }}', '1'))
                (root / 'changed_files.txt').write_text('src/lib.rs\n')
                (root / 'src').mkdir()
                (root / 'src/lib.rs').touch()
                cargo = root / 'cargo'
                cargo.write_text('#!/bin/bash\necho "$1" >> calls\n'
                                 'if [ "$1" = mutants ]; then exit 2; fi\nexit 45\n')
                cargo.chmod(0o755)
                env = dict(self.env(seconds), PATH=str(root) + os.pathsep + os.environ['PATH'],
                           GITHUB_SHA='a' * 40, MUTATION_BASE_REF='main')
                argv = [str(script) if part == '{0}' else part for part in shlex.split(shell)]
                run = subprocess.run(argv, env=env, cwd=root, capture_output=True, timeout=10)
                self.assertEqual(run.returncode, code, run.stderr)
                result = json.loads((root / (marker + '.json')).read_text())
                self.assertEqual(result['terminal_reason'], reason)
                self.assertEqual(result['exit'], code)
                self.assertEqual(result['deadline_mono_ns'], env['CI_BUDGET_MONO_NS'])
                self.assertEqual(result['child_started'], code == 2)
                if code == 2:
                    self.assertEqual((root / 'calls').read_text().splitlines(), ['mutants', 'xtask'])
                    self.assertEqual((root / 'target/mutation/runs/mutants-0/exit-code.txt').read_text(), '2\n')
                else:
                    self.assertFalse((root / 'calls').exists())

    def test_self_hosted_target_setup_never_sweeps_other_runs(self):
        from ci_qualification_test import step_script
        source = (ROOT / '.github/workflows/ci.yml').read_text()
        body = step_script(source, 'Use workspace gate target on self-hosted')
        bindir = self.root / 'bin'
        bindir.mkdir()
        calls = self.root / 'cleanup-calls'
        # Historical cleanup is intercepted even when testing the old workflow:
        # neither find nor rm can touch a real target or a disposable fixture.
        for name in ('find', 'rm'):
            tool = bindir / name
            tool.write_text('#!/bin/sh\nprintf "%s\\n" "$0 $*" >> "$CLEANUP_CALLS"\nexit 1\n')
            tool.chmod(0o755)
        old = self.root / 'tmp' / 'tokmd-gate-target-111-222'
        nested = old / 'debug' / 'deps'
        nested.mkdir(parents=True)
        stamp = time.time() - 4 * 60 * 60
        os.utime(old, (stamp, stamp))
        mtime = old.stat().st_mtime_ns
        output = nested / 'recent-output'
        output.write_text('warm build evidence')
        self.assertEqual(old.stat().st_mtime_ns, mtime)
        self.assertGreater(output.stat().st_mtime_ns, mtime)
        environment = self.root / 'environment'
        run = subprocess.run(['bash', '-e', '-o', 'pipefail', '-c', body], cwd=self.root,
            env=dict(os.environ, PATH=str(bindir) + os.pathsep + os.environ['PATH'],
                     CLEANUP_CALLS=str(calls), GITHUB_WORKSPACE=str(self.root), GITHUB_ENV=str(environment)),
            capture_output=True, text=True, timeout=3)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertFalse(calls.exists(), 'target setup attempted cross-run cleanup')
        self.assertEqual(environment.read_text(), f'CARGO_TARGET_DIR={self.root}/target/ci-gate\n')
        self.assertTrue((self.root / 'target/ci-gate').is_dir())
        self.assertEqual(output.read_text(), 'warm build evidence')
        self.assertEqual(old.stat().st_mtime_ns, mtime)

    def test_actual_children_consume_same_budget_across_phases(self):
        # Run the production CLI entry point for each phase. The child commands
        # are real processes. Starting a fresh interpreter for each wrapper
        # would charge unrelated import time even after the deadline elapsed.
        def phase(name, code):
            with patch.object(sys, 'argv', self.command(name, code)[1:]):
                return ci_budget.main()

        ready = self.root / 'setup-ready'
        setup = (f'import pathlib,time; pathlib.Path({str(ready)!r}).write_text(str(time.monotonic())); '
                 'time.sleep(0.15)')
        start = time.monotonic()
        env = self.env(1.2)
        with patch.dict(os.environ, CI_BUDGET_MONO_NS=env['CI_BUDGET_MONO_NS']):
            first = phase('setup', setup)
            second = phase('core', 'import time; time.sleep(3)')
            third = phase('advisory', 'raise Exception("must not launch")')
        self.assertLess(time.monotonic() - start, 1.8)
        self.assertTrue(ready.exists(), 'setup child never reached readiness')
        startup = float(ready.read_text()) - start
        self.assertEqual((first, second, third), (0, 124, 124),
                         f'setup child ready after {startup:.3f}s')
        receipts = {phase: json.loads((self.root / f'{phase}.json').read_text())
                    for phase in ('setup', 'core', 'advisory')}
        self.assertEqual({r['deadline_mono_ns'] for r in receipts.values()}, {env['CI_BUDGET_MONO_NS']})
        self.assertTrue(receipts['core']['child_started'])
        self.assertTrue(receipts['core']['timed_out'])
        self.assertFalse(receipts['advisory']['child_started'])

    def test_source_failures_including124_and137_are_preserved_as_source_failures(self):
        for status in (2, 124, 137):
            with self.subTest(status=status):
                run = subprocess.run(self.command('source', f'raise SystemExit({status})'), env=self.env(3), timeout=4)
                self.assertEqual(run.returncode, status)
                self.assertEqual(json.loads((self.root / 'source.json').read_text())['terminal_reason'], 'source_failed')

    def test_timeout_kills_term_ignoring_child_group_and_records_truthful_marker(self):
        pidfile = self.root / 'descendant'
        code = '''import subprocess,sys,time,signal
signal.signal(signal.SIGTERM, signal.SIG_IGN)
p=subprocess.Popen([sys.executable,"-c","import signal,time; signal.signal(signal.SIGTERM,signal.SIG_IGN); time.sleep(30)"])
open(sys.argv[1],"w").write(str(p.pid))
time.sleep(30)
'''
        command = self.command('timeout', code)
        command.append(str(pidfile))
        run = subprocess.run(command, env=self.env(0.6), timeout=3)
        self.assertEqual(run.returncode, 124)
        descendant = int(pidfile.read_text())
        proc = Path(f'/proc/{descendant}/stat')
        try:
            state = proc.read_text().split()[2]
        except FileNotFoundError:
            state = None
        self.assertIn(state, (None, 'Z'), 'descendant still executing')
        receipt = json.loads((self.root / 'timeout.json').read_text())
        self.assertEqual(receipt['terminal_reason'], 'budget_exhausted')
        self.assertTrue(receipt['timed_out'])

    def test_cancellation_terminates_unique_child_and_next_command_can_recover(self):
        ready = self.root / 'ready'
        command = self.command('cancel', f'import pathlib,time; pathlib.Path({str(ready)!r}).touch(); time.sleep(30)')
        process = subprocess.Popen(command, env=self.env(10))
        self.addCleanup(lambda: process.poll() is None and process.kill())
        limit = time.monotonic() + 2
        while not ready.exists() and time.monotonic() < limit:
            time.sleep(.01)
        self.assertTrue(ready.exists())
        process.send_signal(signal.SIGTERM)
        self.assertEqual(process.wait(timeout=3), 143)
        self.assertEqual(json.loads((self.root / 'cancel.json').read_text())['terminal_reason'], 'cancelled')
        recovery = subprocess.run(self.command('recovery', 'raise SystemExit(0)'), env=self.env(3), timeout=4)
        self.assertEqual(recovery.returncode, 0)

    def test_action_allowance_and_finalization_share_same_unreset_anchor(self):
        output, receipt = self.root / 'output', self.root / 'final.json'
        env = self.env(125)
        run = subprocess.run([sys.executable, str(BUDGET), 'allowance', '--output', str(output)], env=env, timeout=3)
        self.assertEqual(run.returncode, 0)
        self.assertEqual(output.read_text(), 'minutes=1\n')
        for seconds, expected in ((1, 0), (-1, 124)):
            run = subprocess.run([sys.executable, str(BUDGET), 'finalize', '--receipt', str(receipt)], env=self.env(seconds), timeout=3)
            self.assertEqual(run.returncode, expected)
            self.assertEqual(json.loads(receipt.read_text())['terminal_reason'], 'within_budget' if expected == 0 else 'budget_exhausted')

    def test_actual_setup_anchor_and_action_phases_refuse_expired_budget(self):
        from ci_qualification_test import step_script
        source = (ROOT / '.github/workflows/ci.yml').read_text()
        body = step_script(source, 'Anchor shared setup budget')
        output, environment = self.root / 'output', self.root / 'env'
        env = dict(os.environ, QUALIFICATION_DEADLINE=str(int(time.time()) + 190),
                   GITHUB_OUTPUT=str(output), GITHUB_ENV=str(environment))
        run = subprocess.run(['bash', '-e', '-c', body], env=env, timeout=3)
        self.assertEqual(run.returncode, 0)
        anchor = dict(line.split('=', 1) for line in environment.read_text().splitlines())
        self.assertGreater(int(anchor['CI_BUDGET_MONO_NS']), time.monotonic_ns())
        self.assertEqual(output.read_text(), 'minutes=2\n')
        for phase in ('Allocate toolchain budget', 'Allocate cache budget', 'Allocate advisory review budget', 'Allocate receipt upload budget'):
            script = step_script(source, phase)
            run = subprocess.run(['bash', '-e', '-c', script], cwd=ROOT,
                                 env=dict(self.env(-1), GITHUB_OUTPUT=str(output)), capture_output=True, timeout=3)
            self.assertEqual(run.returncode, 124, phase)
        run = subprocess.run(['bash', '-e', '-c', body], env=dict(env, QUALIFICATION_DEADLINE='1'), timeout=3)
        self.assertEqual(run.returncode, 124)

    def test_production_producer_stops_after_real_child_cancellation(self):
        from ci_qualification_test import step_script
        source = (ROOT / '.github/workflows/ci.yml').read_text()
        (self.root / 'scripts').mkdir()
        shutil.copyfile(BUDGET, self.root / 'scripts/ci_budget.py')
        bindir = self.root / 'bin'
        bindir.mkdir()
        ready, calls = self.root / 'ready', self.root / 'calls'
        cargo = bindir / 'cargo'
        cargo.write_text('#!/bin/bash\necho "$*" >> "$CALLS"\nif [ "$(wc -l < "$CALLS")" = 1 ]; then echo "$PPID" > "$READY"; sleep 10; fi\n')
        cargo.chmod(0o755)
        env = dict(self.env(125), PATH=str(bindir) + os.pathsep + os.environ['PATH'],
                   RUNNER_KIND='github', GITHUB_EVENT_NAME='pull_request', CALLS=str(calls), READY=str(ready))
        with open(self.root / 'producer.log', 'w') as log:
            process = subprocess.Popen(['bash', '-e', '-o', 'pipefail', '-c', step_script(source, 'Fast precontext and launch core gate')],
                                       cwd=self.root, env=env, stdout=log, stderr=subprocess.STDOUT)
            self.addCleanup(lambda: process.poll() is None and process.kill())
            until = time.monotonic() + 2
            while not ready.exists() and time.monotonic() < until:
                time.sleep(.01)
            self.assertTrue(ready.exists())
            os.kill(int(ready.read_text()), signal.SIGTERM)
            self.assertEqual(process.wait(timeout=5), 143)
        self.assertEqual(len(calls.read_text().splitlines()), 1)
        receipt = json.loads((self.root / 'target/ci-core/core_exit.json').read_text())
        self.assertEqual(receipt['terminal_reason'], 'cancelled')
        self.assertFalse((self.root / 'target/ci-core/test_exit').exists())

    def test_production_final_receipt_preserves_source124_and_cancellation(self):
        from ci_qualification_test import step_script
        source = (ROOT / '.github/workflows/ci.yml').read_text()
        markers = self.root / 'target/ci-core'
        markers.mkdir(parents=True)
        env = dict(os.environ, UB_OUTCOME='skipped', RUNNER_KIND='github', HEAD_SHA='a' * 40,
                   GITHUB_WORKFLOW='CI', GITHUB_RUN_ID='734', GITHUB_RUN_ATTEMPT='1',
                   GITHUB_JOB='tokmd-rust-result', GITHUB_STEP_SUMMARY=str(self.root / 'summary'))
        for reason, status, expected in (('source_failed', 124, 'core_proof_failed'), ('cancelled', 143, 'core_proof_cancelled')):
            for marker in ('core_exit', 'test_exit', 'xtask_test_exit', 'proof_policy_exit'):
                (markers / marker).write_text(str(status if marker == 'core_exit' else 0) + '\n')
            (markers / 'core_exit.json').write_text(json.dumps(dict(terminal_reason=reason)))
            run = subprocess.run(['bash', '-e', '-o', 'pipefail', '-c', step_script(source, 'Write UB Review observability receipt')],
                                 cwd=self.root, env=env, capture_output=True, text=True, timeout=3)
            self.assertEqual(run.returncode, 0, run.stderr)
            receipt = json.loads((markers / 'ub-review-receipt.json').read_text())
            self.assertEqual(receipt['terminal_reason'], expected)
            self.assertEqual(receipt['timeout_classification'], 'not_timeout')

    def test_reporter_reuses_only_the_exact_selected_compiler_through_actual_boundary(self):
        from ci_qualification_test import step_script
        source = (ROOT / '.github/workflows/ci.yml').read_text()
        body = step_script(source, 'Reuse an already selected compiler')
        script = self.root / 'probe.sh'
        script.write_text(body)
        bindir = self.root / 'bin'
        bindir.mkdir()
        rustup = bindir / 'rustup'
        rustup.write_text('#!/bin/bash\nprintf "%s\\n" "$INSTALLED_RUSTC"\n')
        rustup.chmod(0o755)
        shell = 'python3 scripts/ci_budget.py run --marker target/ci-budget/compiler-probe --reserve-seconds 0 -- bash --noprofile --norc -e -o pipefail {0}'
        self.assertIn('shell: ' + shell, source)

        def probe(installed):
            # Share only the read-only probe and rustup stub. The production
            # shell writes a fixed relative marker, so each case needs its own cwd.
            with tempfile.TemporaryDirectory(dir=self.root) as directory:
                root = Path(directory)
                (root / 'scripts').mkdir()
                shutil.copyfile(BUDGET, root / 'scripts/ci_budget.py')
                output, environment = root / 'output', root / 'environment'
                env = dict(self.env(5), PATH=str(bindir) + os.pathsep + os.environ['PATH'],
                           GITHUB_OUTPUT=str(output), GITHUB_ENV=str(environment),
                           EXPECTED_RUSTC='rustc 1.95.0 (qualified)',
                           EXPECTED_TOOLCHAIN='stable-x86_64-unknown-linux-gnu', INSTALLED_RUSTC=installed)
                run = subprocess.run(shlex.split(shell.replace('{0}', str(script))), cwd=root,
                                     env=env, capture_output=True, text=True, timeout=4)
                return run, output.read_text() if output.exists() else '', environment.exists()

        cases = [('rustc 1.95.0 (qualified)', 'true'), ('rustc 1.94.0 (older)', 'false'), ('', 'false')]
        with ThreadPoolExecutor(max_workers=3) as pool:
            results = list(pool.map(probe, (installed for installed, _ in cases)))
        for (installed, expected), (run, output, configured) in zip(cases, results):
            with self.subTest(installed=installed):
                self.assertEqual(run.returncode, 0, run.stderr)
                self.assertEqual(output, 'ready=' + expected + '\n')
                self.assertEqual(configured, expected == 'true')


if __name__ == '__main__':
    unittest.main()
