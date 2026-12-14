// The parent test supplies an isolated working directory and user config.
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

const [dir, src, other] = process.argv.slice(2)
const api = createRequire(import.meta.url)(dir)
const esm = await import(pathToFileURL(join(dir, 'index.js')))
const byPath = await api.diff(src, other)
const byOptions = await esm.diff({ from: src, to: other })
for (const delta of [byPath, byOptions]) {
  assert.equal(delta.mode, 'diff')
  assert.equal(delta.from_source, src)
  assert.equal(delta.to_source, other)
  assert.equal(typeof delta.generated_at_ms, 'number')
  assert.equal(delta.totals.old_code, 1)
  assert.equal(delta.totals.new_code, 2)
  assert.equal(delta.totals.delta_code, 1)
  assert.equal(delta.totals.delta_files, 0)
  assert.deepEqual(delta.diff_rows.map(row => [row.lang, row.delta_code]), [['Rust', 1]])
}
assert.deepEqual(byOptions.totals, byPath.totals)
