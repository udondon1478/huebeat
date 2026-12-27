export function restoreTitle(ids: string[], name: (id: string) => string | undefined) {
  const names = ids.map(name)
  const lamps = names.length && names.every(Boolean) ? names.join('、') : (ids.length || '') + '灯'
  return lamps + 'を元に戻せていません'
}
