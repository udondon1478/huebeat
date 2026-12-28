// node --experimental-strip-types --test src/v2/play/keys.test.mjs
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { shortcut, relative, releasePointerFocus } from './keys.ts'

test('persistent controls release pointer focus and retain keyboard focus', () => {
  let blurred = 0
  const currentTarget = { blur: () => blurred++ }
  releasePointerFocus({ detail: 0, currentTarget })
  assert.equal(blurred, 0)
  releasePointerFocus({ detail: 1, currentTarget })
  assert.equal(blurred, 1)
})

globalThis.HTMLElement = class {
  constructor(tag) {
    this.tag = tag
    this.isContentEditable = tag === 'editable'
  }
  closest(selector) {
    return selector.split(',').includes(this.tag)
  }
}

test('performance keys, hold, repeat and manual pad scope', () => {
  const key = (code, opts = {}, hand = false) => shortcut({ code, ...opts }, hand)
  assert.equal(key('KeyB'), 'black')
  assert.equal(key('KeyT'), 'cue')
  assert.equal(key('KeyT', {}, true), 'cue')
  assert.equal(key('KeyH'), 'keep')
  assert.equal(key('KeyN'), 'next')
  assert.equal(key('KeyM'), 'panel')
  assert.deepEqual(key('ArrowUp', { repeat: true }), { adjust: 5 })
  assert.deepEqual(key('ArrowDown'), { adjust: -5 })
  assert.equal(key('Digit8'), undefined)
  assert.deepEqual(key('Digit0', {}, true), { look: 9 })
  assert.deepEqual(key('Digit9', {}, true), { look: 8 })
  assert.deepEqual(key('Digit8', {}, true), { look: 7 })
  for (const code of ['KeyB', 'KeyT', 'KeyH', 'KeyN', 'KeyM', 'Digit1']) {
    assert.equal(key(code, { repeat: true }, true), undefined)
  }
  for (const code of ['KeyB', 'KeyT', 'ArrowDown', 'KeyM', 'Digit2']) {
    for (const flag of ['metaKey', 'ctrlKey', 'shiftKey', 'altKey', 'isComposing']) {
      assert.equal(key(code, { [flag]: true }, true), undefined)
    }
    assert.equal(key(code, { keyCode: 229 }, true), undefined)
    for (const tag of ['input', 'textarea', 'select', 'editable']) {
      assert.equal(key(code, { target: new HTMLElement(tag) }, true), undefined)
    }
  }
})

test('fader uses travel only, with saturation', () => {
  assert.equal(relative(73, 200, 200, 400), 73)
  assert.equal(relative(73, 200, 300, 400), 48)
  assert.equal(relative(73, 200, 0, 400), 100)
  assert.equal(relative(73, 200, 700, 400), 0)
})
