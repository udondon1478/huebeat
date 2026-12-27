import { test } from 'node:test'
import assert from 'node:assert/strict'
import { T, LOOKS, SOLO, tail, hit } from './looks.ts'
import prototype from '../../../../design/v2/prototype/conductor.js'

test('all nine pad legends use prototype settings and patterns', () => {
  assert.deepEqual(SOLO, prototype.SOLO)
  assert.deepEqual(T, prototype.T)
  assert.deepEqual(Object.keys(LOOKS), Object.keys(prototype.LOOKS))
  for (const [id, pattern] of Object.entries(LOOKS)) {
    const ref = prototype.LOOKS[id]
    assert.equal(pattern.name, ref.name)
    for (const span of [1, 2, 4]) {
      for (let x = 0; x < 128; x++) {
        const kk = x / 16
        const n = Math.floor(kk / span)
        const s = {
          t: kk * 2,
          k: n * span, n, span,
          hit: (d) => span > 1 ? tail(kk - n * span, span, d) : hit(kk, d),
          low: false,
          still: 0,
          tension: 0.5,
          pick: 1,
          accent: true,
        }
        for (const lamp of [
          { lead: true, i: 0, n: 1, all: 1, N: 4 },
          { lead: false, i: 1, n: 3, all: 2, N: 4 },
        ]) {
          const actual = pattern.f(lamp, s)
          assert.ok(actual.every(Number.isFinite), id)
          assert.deepEqual(actual, ref.f(lamp, s), id)
        }
      }
    }
  }
})
