import { mkdtempSync, writeFileSync, rmSync, rmdirSync, existsSync } from 'node:fs'
import { resolve, join, basename } from 'node:path'
import { homedir } from 'node:os'
import { spawnSync } from 'node:child_process'
import { notices } from './notices.mjs'

// Use the same MSVC path mapping as the current release.
if (process.platform === 'win32') {
  const home = homedir()
  const target = resolve(process.env.CARGO_TARGET_DIR || '../target')
  const roots = [[home, '/home'], [target, '/target']]
  for (const extra of [resolve('..'), process.env.CARGO_HOME]) {
    if (extra && !extra.startsWith(home + '\\')) roots.push([extra, '/src'])
  }
  const flags = process.env.CARGO_ENCODED_RUSTFLAGS?.split('\x1f')
    ?? (process.env.RUSTFLAGS || '').split(/\s+/).filter(Boolean)
  for (const [path, label] of roots) {
    for (const prefix of [path, path.replaceAll('\\', '/')]) {
      const flag = '--remap-path-prefix=' + prefix + '=' + label
      if (!flags.includes(flag)) flags.push(flag)
    }
  }
  if (!flags.includes('link-arg=/PDBALTPATH:%_PDB%')) flags.push('-C', 'link-arg=/PDBALTPATH:%_PDB%')
  process.env.CARGO_ENCODED_RUSTFLAGS = flags.join('\x1f')
  const map = '/experimental:deterministic /pathmap:' + home + '=source'
  const previous = process.env.AWS_LC_SYS_CFLAGS || ''
  if (!previous.includes(map)) process.env.AWS_LC_SYS_CFLAGS = [previous, map].filter(Boolean).join(' ')
}

const staging = mkdtempSync(resolve('src-tauri/.bundle-'))
const config = join(staging, 'resources.json')
try {
  const resources = {
    '../../LICENSE': 'licenses/huebeat-MIT.txt',
    [basename(staging) + '/Libraries.txt']: 'licenses/Libraries.txt',
  }
  const fontNotice = '../src/assets/fonts/OFL.txt'
  if (existsSync(resolve('src-tauri', fontNotice))) resources[fontNotice] = 'licenses/LINESeedJP-OFL.txt'

  writeFileSync(join(staging, 'Libraries.txt'), notices())
  writeFileSync(config, JSON.stringify({ bundle: { resources } }))
  const cli = resolve('node_modules/@tauri-apps/cli/tauri.js')
  const result = spawnSync(process.execPath, [cli, 'build', '--bundles', 'nsis', '--config', config, ...process.argv.slice(2)], {
    stdio: 'inherit',
  })
  if (result.error) throw result.error
  process.exitCode = result.status ?? 1
} finally {
  rmSync(join(staging, 'Libraries.txt'), {force: true})
  rmSync(config, {force: true})
  rmdirSync(staging)
}
