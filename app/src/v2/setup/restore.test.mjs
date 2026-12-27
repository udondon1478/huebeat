import test from 'node:test'
import assert from 'node:assert/strict'
import { restoreTitle } from './restore.ts'

test('unknown lamps show only the count, never journal IDs', () => {
  const name = id => id === 'known' ? '電球 1' : undefined
  assert.equal(restoreTitle(['known','unknown'], name), '2灯を元に戻せていません')
  assert.equal(restoreTitle(['known'], name), '電球 1を元に戻せていません')
})
