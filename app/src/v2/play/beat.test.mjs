import { test } from 'node:test'
import assert from 'node:assert/strict'
import { beatText } from './beat.ts'
test('gate overrides residual noise and the selected mode', () => {
  const p = { signal: true, open: false, ever: true, cue: 'sound', src: 'free' }
  assert.deepEqual(beatText(p, false), ['音が止まったので、消しています', '鳴れば、すぐ点きます'])
  assert.equal(beatText({ ...p, ever: false }, false)[0], '小さな灯だけにしています')
  assert.equal(beatText({ ...p, open: true, signal: false }, false)[0], '音に反応しています')
})
