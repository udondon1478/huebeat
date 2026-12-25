import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type { Commands, Events, Fault } from './types'
import schema from './schema.json' with { type: 'json' }

type Shape = readonly unknown[]
const schemas: Record<string, Shape> = schema
const commandShapes = schema.Commands[1] as unknown as Record<keyof Commands, Shape>
const eventShapes = schema.Events[1] as unknown as Record<keyof Events, Shape>

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function matches(shape: Shape, value: unknown): boolean {
  switch (shape[0]) {
    case 'literal': return value === shape[1]
    case 'boolean': return typeof value === 'boolean'
    case 'string': return typeof value === 'string'
    case 'number': return typeof value === 'number' && Number.isFinite(value)
    case 'range': return typeof value === 'number' && Number.isFinite(value) &&
      value >= (shape[1] as number) && value <= (shape[2] as number) &&
      (!shape[3] || Number.isInteger(value))
    case 'ref': return matches(schemas[shape[1] as string], value)
    case 'array': return Array.isArray(value) && value.every(item => matches(shape[1] as Shape, item))
    case 'union': return shape.slice(1).some(item => matches(item as Shape, value))
    case 'tuple':
      return Array.isArray(value) && value.length === shape.length - 1 &&
        value.every((item, index) => matches(shape[index + 1] as Shape, item))
    case 'object': {
      if (!isRecord(value)) return false
      const fields = shape[1] as Record<string, Shape>
      return Object.keys(value).every(key => Object.hasOwnProperty.call(fields, key)) &&
        Object.entries(fields).every(([key, field]) =>
          field[0] === 'optional'
            ? !Object.hasOwnProperty.call(value, key) || matches(field[1] as Shape, value[key])
            : Object.hasOwnProperty.call(value, key) && matches(field, value[key]))
    }
    default: return false
  }
}

export function validArgs<K extends keyof Commands>(command: K, args: unknown): args is Commands[K]['args'] {
  return matches(commandShapes[command][1] as Shape, args)
}

export function validResult<K extends keyof Commands>(command: K, result: unknown): result is Commands[K]['result'] {
  if (!isRecord(result) || Object.keys(result).length !== 2) return false
  return result.ok === true && matches(commandShapes[command][2] as Shape, result.value) ||
    result.ok === false && matches(schema.Fault, result.error)
}

export function validEvent<K extends keyof Events>(event: K, payload: unknown): payload is Events[K] {
  return matches(eventShapes[event], payload)
}

export async function call<K extends keyof Commands>(command: K, args: Commands[K]['args']): Promise<Commands[K]['result']> {
  try {
    if (validArgs(command, args)) {
      const response: unknown = await invoke(command, { args })
      if (validResult(command, response)) return response
    }
  } catch {
    // Transport errors share the contract's failure envelope.
  }
  const error: Fault = {
    code: 'transport', source: 'session', retryable: true, message: 'IPC request failed', lamp_ids: [],
  }
  return { ok: false, error }
}

export function subscribe<K extends keyof Events>(event: K, receive: (payload: Events[K]) => void) {
  let lastSeq = -1
  return listen<unknown>(event, ({ payload }) => {
    if (!validEvent(event, payload) || payload.seq <= lastSeq) return
    lastSeq = payload.seq
    receive(payload)
  })
}
