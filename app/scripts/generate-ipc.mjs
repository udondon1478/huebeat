import { readFileSync, writeFileSync } from 'node:fs'
import ts from 'typescript'

const source = ts.createSourceFile('types.ts', readFileSync(new URL('../src/ipc/types.ts', import.meta.url), 'utf8'), ts.ScriptTarget.Latest, true)
const schema = {}

function read(node) {
  if (ts.isLiteralTypeNode(node)) return ['literal', JSON.parse(node.literal.getText(source).replaceAll("'", '"'))]
  if (ts.isArrayTypeNode(node)) return ['array', read(node.elementType)]
  if (ts.isTupleTypeNode(node)) return ['tuple', ...node.elements.map(read)]
  if (ts.isUnionTypeNode(node)) return ['union', ...node.types.map(read)]
  if (ts.isTypeLiteralNode(node)) {
    return ['object', Object.fromEntries(node.members.map(field => [field.name.text, read(field.type)]))]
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
  schema[declaration.name.text] = read(declaration.type)
}
schema.SettingsPatch = ['object', Object.fromEntries(Object.entries(schema.PublicSettings[1])
  .filter(([name]) => name !== 'schema_version').map(([name, type]) => [name, ['optional', type]]))]
schema.Restore[1].target = schema.Target.slice(1).find(([, fields]) => fields.kind[1] === 'hue')
writeFileSync(new URL('../src/ipc/schema.json', import.meta.url), JSON.stringify(schema) + '\n')
