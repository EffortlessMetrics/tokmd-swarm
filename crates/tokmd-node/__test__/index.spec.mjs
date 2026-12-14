import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath, pathToFileURL } from 'node:url'

const root = fileURLToPath(new URL('../', import.meta.url))
const require = createRequire(import.meta.url)
const addons = readdirSync(root).filter(name => /^tokmd\..+\.node$/.test(name))
assert.ok(addons.length, 'Build the native addon first with npm run build:debug')

test('the development package loads the adjacent native build', async () => {
  const api = require(root)
  const esm = await import(pathToFileURL(join(root, 'index.js')))
  const local = addons.find(file => require.cache[join(root, file)])
  assert.ok(local, 'a locally built .node file must have loaded')
  assert.equal(api.version, require(join(root, local)).version)
  assert.equal(esm.module, api.module)
  assert.equal(esm.export, api.export)
})

// Load each wrapper as an installed package without modifying the checkout.
for (const entry of ['.', 'npm']) {
  test(`load ${entry}/index.js from CommonJS and ESM`, async t => {
    const dir = mkdtempSync(join(tmpdir(), 'tokmd-node-'))
    t.after(() => rmSync(dir, { recursive: true, force: true }))
    const manifest = JSON.parse(readFileSync(join(root, entry, 'package.json'), 'utf8'))
    for (const file of ['index.js', 'package.json']) {
      copyFileSync(join(root, entry, file), join(dir, file))
    }
    // The optional package forwards to the real addon. Windows locks a loaded
    // DLL, so leave the native file in the build directory during cleanup.
    for (const file of addons) {
      const target = file.slice('tokmd.'.length, -'.node'.length)
      const dependency = manifest.name + '-' + target
      assert.equal(manifest.optionalDependencies[dependency], manifest.version, dependency)
      const pkg = join(dir, 'node_modules', dependency)
      mkdirSync(pkg, { recursive: true })
      writeFileSync(join(pkg, 'index.js'), `module.exports = require(${JSON.stringify(join(root, file))})`)
    }
    const api = require(dir)
    const esm = await import(pathToFileURL(join(dir, manifest.main)))
    for (const name of ['version', 'schemaVersion', 'runJson', 'run', 'lang', 'module', 'export', 'analyze', 'cockpit', 'diff']) {
      assert.equal(typeof api[name], 'function', name)
      assert.equal(esm[name], api[name], name)
    }
    assert.equal(api.version(), manifest.version)
    assert.ok(Number.isInteger(api.schemaVersion()) && api.schemaVersion() > 0)

    const info = JSON.parse(await esm.runJson('version', '{}'))
    assert.equal(info.ok, true)
    assert.equal(info.data.version, api.version())
    assert.equal(info.data.schema_version, api.schemaVersion())
    const invalid = JSON.parse(await api.runJson('invalid_mode', '{}'))
    assert.equal(invalid.ok, false)
    assert.equal(invalid.error.code, 'unknown_mode')
    await assert.rejects(api.run('invalid_mode', {}), /unknown_mode/)
    await assert.rejects(api.cockpit({ base: 4 }), /invalid_settings/)

    const src = join(dir, 'src')
    mkdirSync(src)
    writeFileSync(join(src, 'lib.rs'), 'pub fn sample() {}\n')
    const options = { paths: [src], config: 'none', no_ignore: true }
    const summary = await esm.lang({ ...options, top: 2, files: true })
    assert.equal(summary.mode, 'lang')
    assert.equal(summary.args.with_files, true)
    assert.equal(summary.total.code, 1)
    assert.equal(typeof summary.generated_at_ms, 'number')
    assert.deepEqual(summary.rows.map(row => row.lang), ['Rust'])
    for (const mode of ['module', 'export']) {
      const result = await api[mode](options)
      assert.equal(result.mode, mode)
      assert.equal(result.rows.length, 1)
    }
    const analysis = await api.analyze({ ...options, preset: 'estimate' })
    assert.equal(analysis.mode, 'analysis')
    assert.equal(analysis.args.preset, 'estimate')
    assert.equal(analysis.derived.totals.code, 1)
    // Check the serialized settings directly. Derived totals alone cannot
    // distinguish the supplied limit from an integer truncated to zero.
    for (const limit of [2 ** 32 - 1, 2 ** 32, 5 * 1024 ** 3, Number.MAX_SAFE_INTEGER]) {
      const receipt = await api.analyze({
        ...options, preset: 'estimate', max_bytes: limit,
        max_file_bytes: limit, effort_mc_seed: limit,
      })
      assert.equal(receipt.args.max_bytes, limit)
      assert.equal(receipt.args.max_file_bytes, limit)
      assert.equal(receipt.derived.totals.code, 1)
    }
    const nested = await esm.run('analyze', {
      scan: options, analyze: { preset: 'estimate', max_bytes: 2 ** 32 },
    })
    assert.equal(nested.args.max_bytes, 2 ** 32)
    assert.equal(nested.derived.totals.code, 1)
    for (const limit of [-1, 2 ** 32 + 0.5, Number.MAX_SAFE_INTEGER + 1]) {
      await assert.rejects(api.analyze({ ...options, max_bytes: limit }), /invalid_settings/)
    }
    const other = join(dir, 'other')
    mkdirSync(other)
    writeFileSync(join(other, 'lib.rs'), 'pub fn other() {}\npub fn extra() {}\n')
    // Directory diff uses default scan settings. Run it in a separate
    // process with an isolated home, working directory and Tokei config.
    const fixture = fileURLToPath(new URL('./directory-diff.mjs', import.meta.url))
    writeFileSync(join(dir, 'tokei.toml'), [
      'no_ignore = true',
      'no_ignore_dot = true',
      'no_ignore_parent = true',
      'no_ignore_vcs = true',
    ].join('\n'))
    execFileSync(process.execPath, [fixture, dir, src, other], {
      cwd: dir,
      env: {
        ...process.env, HOME: dir, USERPROFILE: dir, XDG_CONFIG_HOME: dir,
        APPDATA: dir, LOCALAPPDATA: dir, GIT_CONFIG_NOSYSTEM: '1',
        GIT_CONFIG_GLOBAL: join(dir, 'absent-git-config'),
      },
    })

    // Saved receipts enter a separate loader.
    const inputs = [
      { path: 'one.rs', text: 'pub fn one() {}' },
      { path: 'two.rs', base64: Buffer.from('pub fn two() {}').toString('base64') },
    ]
    const after = await api.lang({ inputs })
    assert.equal(after.total.code, 2)
    assert.equal('inputs' in after.scan, false)
    await assert.rejects(api.lang({ inputs, paths: [src] }), /invalid_settings/)
    await assert.rejects(api.lang({ inputs: [{ path: 'one.rs', text: '', base64: '' }] }), /invalid_settings/)
    await assert.rejects(api.analyze({ ...options, effort_base_ref: 'main' }), /invalid_settings/)
    const from = join(src, 'lang.json')
    const to = join(other, 'lang.json')
    writeFileSync(from, JSON.stringify(summary))
    writeFileSync(to, JSON.stringify(after))
    for (const delta of [await api.diff(from, to), await esm.diff({ from, to })]) {
      assert.equal(delta.from_source, from)
      assert.equal(delta.to_source, to)
      assert.equal(delta.totals.old_code, 1)
      assert.equal(delta.totals.new_code, 2)
      assert.equal(delta.totals.delta_code, 1)
      assert.equal(delta.totals.delta_files, 1)
      assert.deepEqual(delta.diff_rows.map(row => [row.lang, row.delta_code]), [['Rust', 1]])
    }
  })
}
