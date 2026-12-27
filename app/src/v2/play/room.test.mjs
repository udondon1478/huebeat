import test from 'node:test'
import assert from 'node:assert/strict'
import { roomLayout } from './room.ts'

for (const count of [1,4,10]) test('room layout ' + count, () => {
  for (const x of [-1,0,1]) {
    const input = Array.from({length:count}, (_,i) => Object.freeze({x,strip:i%3===0}))
    const lamps = roomLayout(input,320,120)
    let left = 0
    for (const lamp of lamps) {
      const cx = 0.5 + lamp.x * 0.46
      assert.ok(cx - lamp.radius > left)
      left = cx + lamp.radius
    }
    assert.ok(left < 1)
  }
})
test('preserves channel and horizontal order', () => {
  const [a,b,c] = roomLayout([0.91,0.89,0.9].map(x => ({x,strip:false})),640,240)
  assert.ok(b.x < c.x && c.x < a.x)
})
