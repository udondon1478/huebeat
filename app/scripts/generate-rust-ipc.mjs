import { readFileSync, writeFileSync } from 'node:fs'

const schema = JSON.parse(readFileSync(new URL('../src/ipc/schema.json', import.meta.url), 'utf8'))
const declarations = []
const derive = '#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]'
const pascal = value => value.split('_').map(part => part[0].toUpperCase() + part.slice(1)).join('')
const rename = name => ({ RGB: 'Rgb', None: 'EmptyArgs' })[name] ?? name
const fieldName = name => name === 'ref' ? 'r#ref' : name

function emit(name, body) {
  declarations.push(derive + '\n' + body)
  return name
}

function rust([kind, ...parts], name) {
  switch (kind) {
    case 'ref': return rename(parts[0])
    case 'string': return 'String'
    case 'range':
    case 'number': return 'serde_json::Number'
    case 'boolean': return 'bool'
    case 'literal': {
      if (parts[0] === null) return '()'
      if (typeof parts[0] === 'number') return 'super::Constant<' + parts[0] + '>'
      return emit(name, 'pub enum ' + name + ' { #[serde(rename = "' + parts[0] + '")] ' + pascal(parts[0]) + ' }')
    }
    case 'array': return 'Vec<' + rust(parts[0], name + 'Item') + '>'
    case 'tuple': {
      const items = parts.map((part, index) => rust(part, name + index))
      return items.every(item => item === items[0])
        ? '[' + items[0] + '; ' + items.length + ']'
        : '(' + items.join(', ') + ')'
    }
    case 'object': {
      const fields = Object.entries(parts[0]).map(([key, type]) => {
        const field = 'pub ' + fieldName(key) + ': '
        if (type[0] === 'optional') {
          const inner = rust(type[1], name + pascal(key))
          const nullable = inner.startsWith('Option<') ? ', default, deserialize_with = "super::optional_nullable"' : ''
          return '#[serde(skip_serializing_if = "Option::is_none"' + nullable + ')] ' + field +
            'Option<' + inner + '>,'
        }
        const actual = rust(type, name + pascal(key))
        const required = actual.startsWith('Option<') ? '#[serde(deserialize_with = "super::required_nullable")] ' : ''
        return required + field + actual + ','
      })
      return emit(name, '#[serde(deny_unknown_fields)]\npub struct ' + name + ' {\n' + fields.join('\n') + '\n}')
    }
    case 'union': return union(parts, name)
    default: throw new Error('Unsupported schema: ' + kind)
  }
}

function union(parts, name) {
  if (name === 'LiveAction') {
    parts = parts.map(part => part[0] === 'ref' ? schema[part[1]] : part)
  }
  const nonNull = parts.filter(([kind, value]) => kind !== 'literal' || value !== null)
  if (nonNull.length !== parts.length) {
    const inner = nonNull.length === 1 ? nonNull[0] : ['union', ...nonNull]
    return 'Option<' + rust(inner, name) + '>'
  }
  if (parts.every(([kind, value]) => kind === 'literal' && typeof value === 'number')) {
    if (parts.map(([, value]) => value).join(',') === '0.5,2') return 'super::TempoRatio'
    throw new Error('Unsupported numeric literals in ' + name)
  }
  if (parts.every(([kind]) => kind === 'literal')) {
    const variants = parts.map(([, value]) => '#[serde(rename = "' + value + '")] ' + pascal(value))
    return emit(name, 'pub enum ' + name + ' {\n' + variants.join(',\n') + '\n}')
  }
  if (parts.every(([kind]) => kind === 'object')) {
    const variants = parts.flatMap(([, fields]) => {
      const tags = fields.kind[0] === 'union' ? fields.kind.slice(1) : [fields.kind]
      return tags.map(([, tag]) => {
        const payload = Object.entries(fields).filter(([key]) => key !== 'kind')
          .map(([key, type]) => {
            const actual = rust(type, name + pascal(tag) + pascal(key))
            const required = actual.startsWith('Option<') ? '#[serde(deserialize_with = "super::required_nullable")] ' : ''
            return required + fieldName(key) + ': ' + actual
          })
        return '#[serde(rename = "' + tag + '")] ' + pascal(tag) +
          (payload.length ? ' { ' + payload.join(', ') + ' }' : '')
      })
    })
    return emit(name, '#[serde(tag = "kind", deny_unknown_fields)]\npub enum ' + name + ' {\n' + variants.join(',\n') + '\n}')
  }
  const literals = parts.filter(([kind]) => kind === 'literal')
  const objects = parts.filter(([kind]) => kind === 'object')
  if (literals.length + objects.length !== parts.length) throw new Error('Unsupported union ' + name)
  const action = rust(['union', ...literals], name + 'Action')
  const tagged = rust(['union', ...objects], name + 'Pad')
  return emit(name, '#[serde(untagged)]\npub enum ' + name + ' { Action(' + action + '), Pad(' + tagged + ') }')
}

function define(shape, name) {
  const actual = rust(shape, name)
  if (actual !== name) declarations.push('pub type ' + name + ' = ' + actual + ';')
}

for (const [name, shape] of Object.entries(schema)) {
  if (name === 'Commands') {
    const argsArms = []
    const resultArms = []
    for (const [command, [, args, result]] of Object.entries(shape[1])) {
      const stem = pascal(command.slice(3))
      define(args, stem + 'Args')
      declarations.push('pub type ' + stem + 'Result = WireResult<' + rust(result, stem + 'Value') + '>;')
      argsArms.push('"' + command + '" => round_trip::<' + stem + 'Args>(value),')
      resultArms.push('"' + command + '" => round_trip::<' + stem + 'Result>(value),')
    }
    for (const [kind, arms] of [['args', argsArms], ['result', resultArms]]) {
      declarations.push('#[cfg(test)] pub(super) fn ' + kind + '_round_trip(name: &str, value: serde_json::Value) -> serde_json::Value { match name {\n' +
        arms.join('\n') + '\n_ => panic!("unknown command {name}"),\n}}')
    }
  } else if (name === 'Events') {
    const arms = Object.entries(shape[1]).map(([event, [, type]]) => '"' + event + '" => round_trip::<' + type + '>(value),')
    declarations.push('#[cfg(test)] pub(super) fn event_round_trip(name: &str, value: serde_json::Value) -> serde_json::Value { match name {\n' +
      arms.join('\n') + '\n_ => panic!("unknown event {name}"),\n}}')
  } else {
    define(shape, rename(name))
  }
}

writeFileSync(new URL('../src-tauri/src/ipc/types.rs', import.meta.url),
  '// Generated by app/scripts/generate-rust-ipc.mjs.\nuse serde::{Deserialize, Serialize};\nuse super::WireResult;\n' +
  '#[cfg(test)] use super::round_trip;\n\n' + declarations.join('\n\n') + '\n')
