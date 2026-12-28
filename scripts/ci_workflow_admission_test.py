"""Exercise the same production PR guard in the existing companion workflows."""

import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest

import ci_qualification_test as request_fixture

NODE = request_fixture.NODE

ROOT, step_script = request_fixture.ROOT, request_fixture.step_script

WORKFLOWS = ('bindings-parity', 'ci-policy', 'clippy-exceptions-policy', 'cockpit', 'coverage',
             'no-panic-policy', 'pr-plan', 'proof-executor', 'ripr', 'test-action')


def jobs(source):
    parts = re.split(r'^  ([a-z][a-z0-9-]*):\n', source.split('jobs:\n', 1)[1], flags=re.MULTILINE)
    return list(zip(parts[1::2], parts[2::2]))


def coverage_script(source):
    step = source.split('      - id: coverage_run\n', 1)[1].split('\n      - ', 1)[0]
    return textwrap.dedent(step.split('        run: |\n', 1)[1])


class CompanionAdmissionTests(unittest.TestCase):
    def test_policy_jobs_read_the_reference_cache_and_still_run_on_a_miss(self):
        reference = 'ci-gate-contract-reference'
        readers = (
            ('ci-policy', 'ci-lane-whitelist'),
            ('no-panic-policy', 'check-no-panic-family'),
            ('clippy-exceptions-policy', 'check-clippy-exceptions'),
        )
        for workflow, command in readers:
            with self.subTest(workflow=workflow):
                source = (ROOT / f'.github/workflows/{workflow}.yml').read_text()
                body = dict(jobs(source))[command]
                steps = body.split('\n      - ')
                cache, = [s for s in steps if s.startswith('uses: Swatinem/rust-cache@')]
                inputs = cache.split('\n        with:\n', 1)[1]
                self.assertEqual([line.strip() for line in inputs.splitlines() if line.strip()],
                                 [f'shared-key: {reference}', "save-if: 'false'"])
                self.assertIn('fromJSON(steps.phase_budget_3.outputs.minutes', cache)
                renewal, = [s for s in steps if 'id: phase_budget_4' in s]
                check, = [s for s in steps if f'cargo xtask {command} ' in s]
                self.assertLess(steps.index(cache), steps.index(renewal))
                self.assertLess(steps.index(renewal), steps.index(check))
                self.assertNotIn('cache-hit', body)
                self.assertIn('fromJSON(steps.phase_budget_4.outputs.minutes', check)
                self.assertIn('--strict', check)
                self.assertNotIn('continue-on-error', check)

    def test_every_actual_check_context_is_isolated_from_observation(self):
        paths = [ROOT / '.github/workflows/ci.yml'] + [ROOT / f'.github/workflows/{name}.yml' for name in WORKFLOWS]
        templates = []
        for path in paths:
            for job, body in jobs(path.read_text()):
                match = re.search(r'^    name: (.+)$', body, re.MULTILINE)
                self.assertIsNotNone(match, (path.name, job))
                templates.append((path.name, job, match.group(1)))
        program = r"""const templates=JSON.parse(process.argv[1]);
const contexts=[['pull_request','labeled','ci:qualify'],['push','',''],
  ['pull_request','opened',''],['pull_request','ready_for_review',''],
  ['pull_request','synchronize',''],['pull_request','labeled','ordinary']];
const output=contexts.map(([event,action,label])=>{
  const github={event_name:event,event:{action,label:{name:label}}};
  return templates.map(([, , template])=>template.replace(/\$\{\{ (.*?) \}\}/g,(_,expression)=>String(eval(expression))));
}); process.stdout.write(JSON.stringify(output));"""
        run = subprocess.run([NODE, '-e', program, json.dumps(templates)], capture_output=True, text=True, timeout=5)
        self.assertEqual(run.returncode, 0, run.stderr)
        qualified, pushed, *observations = json.loads(run.stdout)
        self.assertEqual(qualified, pushed, 'Non-PR names must retain the qualification names')
        self.assertIn('Tokmd Rust Result', qualified)
        self.assertEqual(len(templates), 35)
        for index, (workflow, job, _) in enumerate(templates):
            with self.subTest(workflow=workflow, job=job):
                for names in observations:
                    self.assertNotIn(names[index], qualified,
                        'An observation can overwrite an existing qualification context on the same head')

    def test_shared_release_checks_keep_both_blocking_commands_and_renew_only_remaining_time(self):
        source = (ROOT / '.github/workflows/ci.yml').read_text()
        workflow = dict(jobs(source))
        self.assertNotIn('version-consistency', workflow)
        release = workflow['publish-plan']
        self.assertEqual(release.count('dtolnay/rust-toolchain@stable'), 1)
        self.assertNotIn('continue-on-error', release)
        self.assertIn("needs.deny.result == 'success'", release)
        commands = re.findall(r'^        run: (cargo .+)$', release, re.MULTILINE)
        self.assertEqual(commands, ['cargo xtask publish-surface --json --verify-publish',
                                    'cargo xtask version-consistency'])
        self.assertLess(release.index(commands[0]), release.index('id: phase_budget_5'))
        self.assertLess(release.index(commands[1]), release.index('Finalize shared qualification budget'))
        metadata = release.split('      - name: Allocate phase 5 budget', 1)[1].split(
            '      - name: Finalize shared qualification budget', 1)[0]
        self.assertIn('python scripts/ci_budget.py allowance --reserve-seconds 0 --max-minutes 20', metadata)
        self.assertIn('fromJSON(steps.phase_budget_5.outputs.minutes', metadata)
        guards = re.findall(r'^        if: \$\{\{ (.+) \}\}$', metadata, re.MULTILINE)
        self.assertEqual(len(guards), 2)
        program = r"""const [allocate, check] = JSON.parse(process.argv[1]);
const status = outcome => ({outcome});
for (const [stop, source, setup, surface, budget, admitted, executed] of [
  [false,'success','success','success','success',true,true],
  [false,'success','success','failure','success',true,true],
  [false,'success','success','success','failure',true,false],
  [false,'failure','skipped','skipped','skipped',false,false],
  [false,'success','failure','skipped','skipped',false,false],
  [true,'success','success','success','success',false,false],
]) {
  const cancelled = () => stop;
  const success = () => surface === 'success';
  const steps = {job_budget:status(source),release_toolchain:status(setup),phase_budget_5:status(budget)};
  if (eval(allocate) !== admitted || eval(check) !== executed)
    throw Error(JSON.stringify({stop,source,setup,surface,budget}));
}"""
        run = subprocess.run([NODE, '-e', program, json.dumps(guards)], capture_output=True, text=True, timeout=5)
        self.assertEqual(run.returncode, 0, run.stderr)
        actuals = workflow['ci-actuals']
        self.assertIn('      - publish-plan\n', actuals)
        self.assertIn('"Publish Surface + Version consistency": "publish-plan"', actuals)
        self.assertNotIn('version-consistency', actuals)

    def test_ci_timings_observe_proof_jobs_in_the_current_attempt_without_waiting(self):
        workflow = dict(jobs((ROOT / '.github/workflows/ci.yml').read_text()))
        actuals = workflow.pop('ci-actuals')
        needs = actuals.split('    needs:\n', 1)[1].split('    steps:\n', 1)[0]
        proofs = {'affected-plan', 'fast-proof-run'}
        self.assertCountEqual(re.findall(r'^      - (\S+)$', needs, re.MULTILINE), workflow.keys() - proofs)

        # Exercise the literal sidecar with qualified display names. Only the
        # observation prefix or suffix is conditional in these job names.
        rows, expected = [], {}
        for seconds, (key, body) in enumerate(workflow.items(), start=1):
            template = re.search(r'^    name: (.+)$', body, re.MULTILINE).group(1)
            name = re.sub(r'\$\{\{ .*? \}\}', '', template)
            rows.append(dict(name=name, status='completed', conclusion='success', labels=['ubuntu-latest'],
                             started_at='2026-01-01T00:00:00Z',
                             completed_at=f'2026-01-01T00:00:{seconds:02d}Z'))
            expected[key] = dict(duration_seconds=seconds, runner='ubuntu-latest')
            if key in proofs:
                expected[key]['observed_result'] = 'success'
        # Include unsuccessful, incomplete and unknown jobs. A full first
        # page forces the collector to fetch the successful rows on page two.
        excluded = [dict(rows[0], conclusion=r, completed_at='2026-01-01T00:02:00Z')
                    for r in ('skipped', 'failure', 'cancelled')]
        excluded += [dict(rows[1], started_at=None), dict(rows[2], completed_at=None)]
        script = step_script(actuals, 'Generate CI timings sidecar')
        sidecar = script.split("python - <<'PY'\n", 1)[1].split('\nPY\n', 1)[0]
        harness = """
import io, json, runpy, sys
from unittest.mock import patch
pages = iter(enumerate(json.load(sys.stdin), start=1))
def request(req, timeout):
    page, jobs = next(pages)
    expected = f'https://api.github.com/repos/example/repo/actions/runs/123/attempts/2/jobs?per_page=100&page={page}'
    if req.full_url != expected:
        raise AssertionError(req.full_url)
    return io.StringIO(json.dumps({'jobs': jobs}))
with patch('urllib.request.urlopen', request):
    runpy.run_path('sidecar.py')
"""

        def collect(payload):
            pages = [[dict(rows[0], name='unknown')] * 100, payload]
            with tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                (root / 'target/ci').mkdir(parents=True)
                (root / 'sidecar.py').write_text(sidecar)
                run = subprocess.run([sys.executable, '-I', '-c', harness], cwd=root, input=json.dumps(pages),
                                     env=dict(GITHUB_REPOSITORY='example/repo', GITHUB_RUN_ID='123',
                                              GITHUB_RUN_ATTEMPT='2'), text=True, capture_output=True, timeout=5)
                self.assertEqual(run.returncode, 0, run.stderr)
                return json.loads((root / 'target/ci/timings.json').read_text())

        self.assertEqual(collect(rows + excluded), expected)
        partial = [row for key, row in zip(workflow, rows) if key != 'fast-proof-run']
        self.assertEqual(collect(partial), {k: v for k, v in expected.items() if k != 'fast-proof-run'})
        for change in (dict(status='in_progress'), dict(conclusion='skipped'), dict(conclusion='failure'),
                       dict(completed_at=None), dict(started_at='invalid'), dict(started_at=42),
                       dict(started_at='2026-01-01T00:00:00'), dict(completed_at='2025-12-31T23:59:59Z')):
            with self.subTest(change=change):
                partial = [dict(row, **change) if key in proofs else row
                           for key, row in zip(workflow, rows)]
                self.assertEqual(collect(partial), {k: v for k, v in expected.items() if k not in proofs})

    def test_job_selection_ignores_other_labels_even_when_qualification_label_is_present(self):
        # Evaluate the literal job guards before checkout. The Rust verdict must
        # still start on an explicit request when admission or the baseline fails.
        conditions = {}
        for name in ('ci', *WORKFLOWS):
            source = (ROOT / f'.github/workflows/{name}.yml').read_text()
            for job, body in jobs(source):
                if name == 'ci' and job not in ('admission', 'tokmd-rust-result'):
                    continue
                match = re.search(r'^    if: (.+(?:\n      .+)*)$', body, re.MULTILINE)
                self.assertIsNotNone(match, (name, job))
                conditions[f'{name}/{job}'] = match.group(1).removeprefix('>-').strip()
        self.assertEqual(len(conditions), 18)
        program = r"""const guards = JSON.parse(process.argv[1]);
const always = () => true;
const contains = (values, value) => values.includes(value);
const samples = [
  ['pull_request','labeled','ci:qualify',[]],
  ['pull_request','labeled','ci:qualify',['coverage']],
  ['pull_request','labeled','ci:qualify',['full-ci']],
  ['pull_request','labeled','windows',['ci:qualify','coverage']],
  ['pull_request','labeled','coverage',['ci:qualify','coverage']],
  ['pull_request','synchronize','ci:qualify',['ci:qualify','full-ci']],
  ['pull_request','opened','',['ci:qualify','full-ci']],
  ['push','','',[]], ['workflow_dispatch','','',[]],
];
for (const [job, guard] of Object.entries(guards)) {
  const actual = samples.map(([event, action, label, labels]) => {
    const github = {event_name:event, event:{action,label:{name:label}}};
    return eval(guard.replaceAll('github.event.pull_request.labels.*.name', 'labels'));
  });
  const expected = [job !== 'coverage/coverage',true,true,false,false,false,false,true,true];
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw Error(JSON.stringify({job, actual, expected}));
  }
}"""
        run = subprocess.run([NODE, '-e', program, json.dumps(conditions)], capture_output=True, text=True, timeout=5)
        self.assertEqual(run.returncode, 0, run.stderr)

    def test_actual_triggers_and_every_job_gate_precede_heavywork(self):
        count = 0
        for name in WORKFLOWS:
            source = (ROOT / f'.github/workflows/{name}.yml').read_text()
            pr = source.split('  pull_request:\n', 1)[1].split('\npermissions:', 1)[0]
            self.assertIn('    types: [labeled]\n', pr, name)
            self.assertNotRegex(pr, r'types:.*(?:opened|synchronize|ready_for_review|converted_to_draft)')
            for job, body in jobs(source):
                with self.subTest(workflow=name, job=job):
                    count += 1
                    guard = body.index('- name: Admit explicit PR qualification')
                    self.assertLess(body.index('uses: actions/checkout@'), guard)
                    after_checkout = body.split('uses: actions/checkout@', 1)[1].split('- name: Admit explicit PR qualification', 1)[0]
                    self.assertNotIn('cargo ', after_checkout)
                    for marker in ('uses: dtolnay/', 'uses: Swatinem/', 'uses: ./'):
                        if marker in body:
                            self.assertLess(guard, body.index(marker))
                    self.assertIn('Finalize explicit PR qualification budget', body)
        self.assertEqual(count, 16)

    def test_actual_guard_entrypoints_accept_subject_and_refuse_stale_or_unrequested(self):
        # Every job invokes the same checked-in shell and validator. Execute each
        # distinct literal body; equivalent copies need not repeat source reads.
        scripts = set()
        for name in WORKFLOWS:
            for _, body in jobs((ROOT / f'.github/workflows/{name}.yml').read_text()):
                scripts.add(step_script(body, 'Admit explicit PR qualification'))
        self.assertEqual(len(scripts), 1)
        fixture = request_fixture.AdmissionTests()
        fixture.setUp()
        event, context, refs = fixture.native_request()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'scripts').mkdir()
            for name in ('ci_qualification.py', 'ci_budget.py'):
                shutil.copyfile(ROOT / 'scripts' / name, root / 'scripts' / name)
            bindir = root / 'bin'
            bindir.mkdir()
            git = bindir / 'git'
            git.write_text('#!/bin/bash\nif [ "$1" = rev-parse ]; then echo "$CHECKOUT_SHA"; else printf "%s\\n" "$SOURCE_REFS"; fi\n')
            git.chmod(0o755)
            event_path = root / 'event'
            for action, stale, checkout, expected in (('labeled', False, context['sha'], 0), ('opened', False, context['sha'], 1),
                    ('ready_for_review', False, context['sha'], 1), ('labeled', True, context['sha'], 1), ('labeled', False, 'd' * 40, 1)):
                with self.subTest(action=action, stale=stale, checkout=checkout):
                    output, environment = root / 'output', root / 'env'
                    output.unlink(missing_ok=True)
                    environment.unlink(missing_ok=True)
                    event_path.write_text(json.dumps(dict(event, action=action)))
                    source_refs = dict(refs, **({'refs/heads/main': 'e' * 40} if stale else {}))
                    env = dict(os.environ, PATH=str(bindir) + os.pathsep + os.environ['PATH'], GITHUB_EVENT_PATH=str(event_path),
                        GITHUB_EVENT_NAME='pull_request', GITHUB_REPOSITORY=context['repository'], GITHUB_REF=context['ref'],
                        GITHUB_SHA=context['sha'], GITHUB_WORKFLOW_SHA=context['workflow_sha'], GITHUB_OUTPUT=str(output),
                        GITHUB_ENV=str(environment), CHECKOUT_SHA=checkout,
                        SOURCE_REFS='\n'.join(f'{sha}\t{ref}' for ref, sha in source_refs.items()))
                    # This fixture starts a new companion job, rather than
                    # revalidating the test runner's retained native budget.
                    env.pop('CI_BUDGET_MONO_NS', None)
                    env.pop('QUALIFICATION_DEADLINE', None)
                    run = subprocess.run(['bash', '-e', '-o', 'pipefail', '-c', next(iter(scripts))], cwd=root, env=env,
                                         capture_output=True, text=True, timeout=3)
                    self.assertEqual(run.returncode, expected, run.stderr)
                    if expected == 0:
                        self.assertIn('admitted=true\n', output.read_text())
                        self.assertIn('QUALIFICATION_DEADLINE=' + request_fixture.Q.request_inputs(event, context)[0]['deadline_epoch'] + '\n', environment.read_text())
                        self.assertIn('CI_BUDGET_MONO_NS=', environment.read_text())
                    else:
                        self.assertFalse(output.exists())

    def test_actual_companion_concurrency_never_collides_with_observation(self):
        program = """const [expression, label, sha] = process.argv.slice(1);
const github={event_name:'pull_request',event:{action:'labeled',label:{name:label},pull_request:{number:734}},sha,ref:'refs/pull/734/merge'};
const format=(s,...args)=>s.replace(/\\{(\\d+)\\}/g,(_,i)=>args[Number(i)]);
process.stdout.write(String(eval(expression)));"""
        for name in WORKFLOWS:
            source = (ROOT / f'.github/workflows/{name}.yml').read_text()
            block = source.split('concurrency:\n', 1)[1].split('\nenv:', 1)[0]
            expression = re.search(r'\$\{\{ (.+) \}\}', block).group(1)
            self.assertIn('cancel-in-progress: false', block)
            self.assertIn('queue: max', block)
            values = []
            for label, sha in (('ci:qualify', 'a' * 40), ('ordinary', 'a' * 40), ('ci:qualify', 'b' * 40)):
                run = subprocess.run([NODE, '-e', program, expression, label, sha], capture_output=True, text=True, timeout=3)
                self.assertEqual(run.returncode, 0, run.stderr)
                values.append(run.stdout)
            self.assertEqual(len(set(values)), 3, name)

    def test_coverage_requires_nonempty_report_files(self):
        source = (ROOT / '.github/workflows/coverage.yml').read_text()
        status = coverage_script(source).split("python - <<'PY'\n", 1)[1].split('\nPY\n', 1)[0]
        validate = step_script(source, 'Validate coverage output')
        names = ('coverage.json', 'coverage.txt', 'lcov.info')
        env = dict(os.environ, CLEAN_STATUS='0', TEST_STATUS='0', JSON_STATUS='0',
                   LCOV_STATUS='0', TEXT_STATUS='0', OVERALL_STATUS='0')
        cases = [(None, 'complete')] + [(name, kind) for name in names for kind in ('missing', 'empty', 'directory')]
        for report, kind in cases:
            with self.subTest(report=report, kind=kind), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                output = root / 'target/coverage/coverage-status.json'
                output.parent.mkdir(parents=True)
                for name in names:
                    if name != report:
                        (root / name).write_bytes(b'report\n')
                    elif kind == 'empty':
                        (root / name).touch()
                    elif kind == 'directory':
                        (root / name).mkdir()

                run = subprocess.run([sys.executable, '-c', status], cwd=root, env=env,
                                     capture_output=True, text=True, timeout=10)
                self.assertEqual(run.returncode, 0, run.stderr)
                payload = json.loads(output.read_text(encoding='utf-8'))
                self.assertEqual(payload['schema'], 'tokmd.coverage_workflow_status.v1')
                self.assertEqual(payload['overall_status'], 'success')  # Command exits alone.
                result = subprocess.run(['bash', '-c', validate], cwd=root, capture_output=True, text=True, timeout=10)
                observed = {item['path']: (item['exists'], item['bytes'], item['non_empty'])
                            for item in payload['artifacts']}
                expected = {name: (True, 7, True) if name != report else (kind == 'empty', 0, False)
                            for name in names}
                self.assertEqual((observed, result.returncode == 0), (expected, report is None))

    def test_coverage_propagates_status_and_report_write_errors(self):
        source = (ROOT / '.github/workflows/coverage.yml').read_text()
        script = coverage_script(source)
        # Stub llvm-cov and use this interpreter even on hosts without a python alias.
        fixture = r'''
python() { "$TEST_PYTHON" "$@"; }
cargo() {
    case "$2" in
        clean) return "$CLEAN_RC" ;;
        test) return 0 ;;
        report)
            case "$3" in
                --json|--lcov) echo report > "$5" ;;
                --text) echo report ;;
                *) return 92 ;;
            esac ;;
        *) return 91 ;;
    esac
}
'''
        for blocked in (None, 'status.env', 'coverage-status.json', 'coverage.txt', 'clean'):
            with self.subTest(blocked=blocked), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                folder = root / 'target/coverage'
                folder.mkdir(parents=True)
                if blocked in ('status.env', 'coverage-status.json'):
                    (folder / blocked).mkdir()
                elif blocked == 'coverage.txt':
                    (root / blocked).mkdir()
                env = dict(os.environ, TEST_PYTHON=sys.executable,
                           GITHUB_STEP_SUMMARY='summary', GITHUB_OUTPUT='output',
                           CLEAN_RC='7' if blocked == 'clean' else '0')
                run = subprocess.run(['bash', '-eo', 'pipefail', '-c', fixture + script],
                                     cwd=root, env=env, capture_output=True, text=True, timeout=10)
                if blocked and blocked != 'clean':
                    self.assertNotEqual(run.returncode, 0, blocked)
                    self.assertFalse((root / 'output').exists())
                    continue

                self.assertEqual(run.returncode, 0, run.stderr)
                payload = json.loads((folder / 'coverage-status.json').read_text(encoding='utf-8'))
                codes = [command['exit_code'] for command in payload['commands']]
                self.assertEqual(codes, [7, None, None, None, None] if blocked else [0] * 5)
                self.assertEqual(payload['overall_status'], 'failure' if blocked else 'success')
                self.assertEqual((root / 'output').read_text().strip(), f'overall_status={int(bool(blocked))}')

    def test_non_pr_failure_reporting_is_not_disabled_by_the_pr_gate(self):
        source = (ROOT / '.github/workflows/coverage.yml').read_text()
        block = re.search(r'^      - name: Fail on coverage command failure\n(.*?)(?=^      - |\Z)', source, re.MULTILINE | re.DOTALL).group(1)
        expression = re.search(r'^        if: \$\{\{ (.+) \}\}$', block, re.MULTILINE).group(1)
        program = """const [expression,event,qualified,phase]=process.argv.slice(1);
const github={event_name:event}; const always=()=>true;
const steps=new Proxy({}, {get:(_,key)=>({outcome:key==='qualification_gate'?qualified:phase,outputs:{overall_status:'1'}})});
process.stdout.write(String(eval(expression)));"""
        for event, qualified, phase, expected in (('push','skipped','skipped','true'),('workflow_dispatch','skipped','skipped','true'),
                    ('pull_request','failure','skipped','false'),('pull_request','success','failure','false'),('pull_request','success','success','true')):
            run = subprocess.run([NODE,'-e',program,expression,event,qualified,phase], capture_output=True,text=True,timeout=3)
            self.assertEqual(run.returncode,0,run.stderr)
            self.assertEqual(run.stdout,expected)

    def test_platform_failures_are_named_without_wrapping_the_cargo_result(self):
        workflow = dict(jobs((ROOT / '.github/workflows/ci.yml').read_text()))
        matcher = 'ci/rust-test-matcher.json'
        for job, emit in [('build-macos', 'echo'), ('build-windows', 'Write-Output')]:
            with self.subTest(job=job):
                run = step_script(textwrap.indent(workflow[job], '  '), 'Run tests')
                self.assertEqual(run.strip().splitlines(), [
                    f"{emit} '::add-matcher::{matcher}'",
                    'cargo test --all-features --verbose',
                ])
                self.assertNotIn('continue-on-error', workflow[job])
        rule, = json.loads((ROOT / matcher).read_text())['problemMatcher']
        self.assertEqual(rule['owner'], 'tokmd-rust-tests')
        pattern, = rule['pattern']
        for line in [
            'test selected_pipes_and_unlinked_descriptors_are_read ... FAILED',
            'test module::case ... FAILED',
            "thread 'case' (13) panicked at crates/tokmd/tests/read.rs:19:6:",
            r"thread 'module::case' panicked at tests\failed.rs:1:2:",
            'error: test failed, to rerun pass `-p tokmd --test diff_source_identity`',
            'test crates/tokmd-core/src/lib.rs - (line 12) ... FAILED',
            r'test crates\tokmd-core\src\lib.rs - ffi::run_json (line 12) ... FAILED',
            'test src/lib.rs - checked (line 3) - compile fail ... FAILED',
            'test module::case - should panic ... FAILED',
            'error: doctest failed, to rerun pass `-p tokmd-core --doc`',
        ]:
            match = re.fullmatch(pattern['regexp'], line)
            self.assertIsNotNone(match)
            self.assertEqual(match[pattern['message']], line)
        for line in ['test module::case ... ok', 'test module::case ... ignored',
                     'test result: ok. 1 passed; 0 failed', 'a test module::case ... FAILED',
                     'test src/lib.rs - checked (line 3) ... ok',
                     'test result: FAILED. 0 passed; 1 failed']:
            self.assertIsNone(re.search(pattern['regexp'], line))

    def test_windows_changelog_checks_are_scoped_budgeted_and_nonempty(self):
        workflow = dict(jobs((ROOT / '.github/workflows/ci.yml').read_text()))
        self.assertIn('windows_changelog: ${{ steps.detect.outputs.windows_changelog }}',
                      workflow['detect'])
        windows = workflow['build-windows']
        self.assertNotIn('windows_changelog', windows.split('    steps:', 1)[0])
        self.assertLess(windows.index('cargo test --all-features --verbose'),
                        windows.index('id: phase_budget_5'))
        phase = windows.split('id: phase_budget_5', 1)[1].split('Finalize shared', 1)[0]
        self.assertIn("steps.job_budget.outcome == 'success' && needs.detect.outputs.windows_changelog == 'true'", phase)
        self.assertIn('scripts/ci_budget.py allowance --reserve-seconds 0', phase)
        self.assertIn("steps.phase_budget_5.outcome == 'success'", phase)
        self.assertIn('fromJSON(steps.phase_budget_5.outputs.minutes', phase)
        self.assertNotIn('continue-on-error', windows)
        script = step_script(textwrap.indent(windows, '  '), 'Check staged fragments and junctions')
        names = ['tasks::changelog::tests::' + name for name in (
            'hooks_install_rejects_an_aliased_directory',
            'fragment_creation_rejects_directory_aliases',
            'staged_validation_uses_index_content_and_rejects_noncanonical_keys',
        )]
        rows = [f'test {name} ... ok\r\n' for name in names]
        complete = ''.join(rows)
        with tempfile.TemporaryDirectory() as folder:
            for output, status, expected in [
                (complete, 0, True), (complete, 1, False), ('', 0, False),
                *[(complete.replace(row, ''), 0, False) for row in rows],
                (complete.replace('... ok', '... ignored', 1), 0, False),
            ]:
                with self.subTest(output=output, status=status):
                    fixture = 'cargo() { printf "%s\\n" "$@" > args; printf "%s" "$ROWS"; return "$RC"; }\n'
                    child = subprocess.run(['bash', '-c', fixture + script], cwd=folder,
                                           env=dict(os.environ, RUNNER_TEMP=folder, ROWS=output, RC=str(status)),
                                           capture_output=True, text=True)
                    self.assertEqual(child.returncode == 0, expected, child.stderr)
                    args = (Path(folder) / 'args').read_text().splitlines()
                    self.assertEqual(args, ['test', '--locked', '-p', 'xtask', '--bin', 'xtask',
                                            '--all-features', '--', '--exact', '--test-threads=1',
                                            '--color', 'never', *names])

    def test_satellite_windows_and_companion_phases_refresh_the_same_deadline(self):
        paths = [ROOT / '.github/workflows/ci.yml'] + [ROOT / f'.github/workflows/{name}.yml' for name in WORKFLOWS]
        checked = 0
        for path in paths:
            for name, body in jobs(path.read_text()):
                if path.name == 'ci.yml' and name in ('admission','route','tokmd-rust-result'):
                    continue
                phases = re.findall(r'(?m)^ +id: (phase_budget_[0-9]+)$',body)
                with self.subTest(path=path.name,job=name):
                    self.assertTrue(phases)
                    for phase in phases:
                        self.assertIn(f'fromJSON(steps.{phase}.outputs.minutes',body)
                    self.assertIn('scripts/ci_budget.py allowance --reserve-seconds 0',body)
                    self.assertNotIn('fromJSON(steps.job_budget.outputs.minutes',body)
                    self.assertIn('scripts/ci_budget.py finalize',body)
                    checked += 1
        self.assertEqual(checked,32)


if __name__ == '__main__':
    unittest.main()
