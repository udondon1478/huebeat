import test from 'node:test'
import assert from 'node:assert/strict'
import { shortcutLabel } from './shortcut.ts'

test('optional blackout shortcut is off until registered', () => {
  assert.equal(shortcutLabel(false), 'Ctrl+Shift+B　オフ')
  assert.equal(shortcutLabel(true), 'Ctrl+Shift+B　消灯に使えます')
})
