import test from 'node:test'
import assert from 'node:assert/strict'
import { near, elapsed, feedback, position, seek } from './notes.ts'

test('night selection uses elapsed CSV time including the delay before first light', () => {
  assert.equal(position(450,900,36_000_000),18_000_000)
  assert.equal(elapsed(36_000_000),'10:00:00')
  assert.equal(seek('PageUp',500,10000,[200,1450]),1450)
  assert.equal(seek('PageDown',1450,10000,[200,1450]),200)
  assert.equal(seek('ArrowLeft',500,10000,[]),0)
  assert.equal(seek('ArrowRight',9500,10000,[]),10000)
})

test('copy includes only the selected description, event, choice, time and version', () => {
  const note = { ms: 4321, choice: 'Good', flow: '流れ', nearest: [3700,'Hit'],
    device:'private', area:'private', ip:'private', path:'private', style:7 }
  assert.equal(feedback([note],'1.2.3',n=>n.flow+'　鼓動　熾火'),
    '00:00:04　よかった　流れ　鼓動　熾火　一打 00:00:03　v1.2.3')
})

test('pull shows the start and duration together', () => {
  assert.equal(near({ nearest: [5000, { Pull: 1200 }] }), '暗くした時間 1.2秒 00:00:05')
})
