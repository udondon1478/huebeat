import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { validArgs, validEvent, validResult } from '../src/ipc/client.ts'

const examples = JSON.parse(readFileSync(new URL('../ipc-fixtures/v1/examples.json', import.meta.url), 'utf8'))
for (const { name, args, result, event, invalid_args: invalidArgs } of examples) {
  if (invalidArgs !== undefined) assert.equal(validArgs(name, invalidArgs), false, name)
  for (const [key, value, valid] of [
    ['args', args, validArgs], ['result', result, validResult], ['event', event, validEvent],
  ]) {
    if (value === undefined) continue
    assert.ok(valid(name, value), name + ' ' + key)
    assert.deepEqual(JSON.parse(JSON.stringify(value)), value)
    assert.equal(valid(name, { ...value, unexpected: true }), false)
  }
}
console.log(examples.length + ' shared IPC examples passed')
