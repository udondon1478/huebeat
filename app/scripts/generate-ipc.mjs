import { readFileSync, writeFileSync } from 'node:fs'
import ts from 'typescript'

const source = ts.createSourceFile('types.ts', readFileSync(new URL('../src/ipc/types.ts', import.meta.url), 'utf8'), ts.ScriptTarget.Latest, true)
const schema = {}
const unit = ['range', 0, 1, false]
const unsigned = ['range', 0, Number.MAX_SAFE_INTEGER, true]
const ranges = {
  RGB: ['range', 0, 255, true],
  Position: ['range', -1, 1, false],
  ChannelPair: unsigned,
}
const fieldRanges = {
  confidence: unit, phase: unit, strength: unit, probability: unit, master: unit,
  brightness_min: unit, brightness_max: unit, brightness_limit: unit, section_confidence: unit,
  latency_offset_ms: ['range', -250, 250, true],
  offset_ms: ['range', -250, 250, true],
  delta_ms: ['range', -Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER, true],
  beat_in_bar: ['range', 1, 4, true],
  channel_id: ['range', 0, 255, true],
  duration_ms: ['range', 1, 5000, true],
}

function refine(shape, rule) {
  if (!rule) return shape
  const [kind, ...parts] = shape
  if (kind === 'number') return rule
  if (['array', 'tuple', 'union'].includes(kind)) return [kind, ...parts.map(child => refine(child, rule))]
  return shape
}

function fieldShape(field, node) {
  const range = fieldRanges[field] ??
    (/(_ms$|_drops$|^seq$|^revision$|_revision$|^index$|^step$|^slot$)/.test(field) ? unsigned : undefined)
  return refine(read(node), range)
}

function read(node) {
  if (ts.isLiteralTypeNode(node)) return ['literal', JSON.parse(node.literal.getText(source).replaceAll("'", '"'))]
  if (ts.isArrayTypeNode(node)) return ['array', read(node.elementType)]
  if (ts.isTupleTypeNode(node)) return ['tuple', ...node.elements.map(read)]
  if (ts.isUnionTypeNode(node)) return ['union', ...node.types.map(read)]
  if (ts.isTypeLiteralNode(node)) {
    return ['object', Object.fromEntries(node.members.map(field => {
      const name = field.name.text
      const shape = fieldShape(name, field.type)
      return [name, field.questionToken ? ['optional', shape] : shape]
    }))]
  }
  if (ts.isTypeReferenceNode(node)) {
    const name = node.typeName.getText(source)
    switch (name) {
      case 'Record': return ['object', {}]
      case 'Partial': return ['patch']
      case 'Extract': return ['extract']
      case 'Command': return ['command', ...node.typeArguments.map(read)]
      default: return ['ref', name]
    }
  }
  const keyword = node.getText(source)
  if (['string', 'number', 'boolean'].includes(keyword)) return [keyword]
  throw new Error('Unsupported type: ' + keyword)
}

for (const declaration of source.statements) {
  if (!ts.isTypeAliasDeclaration(declaration) || declaration.typeParameters) continue
  const name = declaration.name.text
  schema[name] = refine(read(declaration.type), ranges[name])
}
const action = kind => schema.LiveAction.find(shape => shape[0] === 'object' && shape[1].kind[1] === kind)[1]
action('master').value = unit
action('tempo_override').bpm = refine(action('tempo_override').bpm, ['range', 40, 240, false])
schema.MidiTrigger[1].channel = ['range', 0, 15, true]
schema.MidiTrigger[1].number = ['range', 0, 127, true]
schema.SettingsPatch = ['object', Object.fromEntries(Object.entries(schema.PublicSettings[1])
  .filter(([name]) => name !== 'schema_version').map(([name, type]) => [name, ['optional', type]]))]
schema.Restore[1].target = schema.Target.slice(1).find(([, fields]) => fields.kind[1] === 'hue')
writeFileSync(new URL('../src/ipc/schema.json', import.meta.url), JSON.stringify(schema) + '\n')
