import assert from 'node:assert/strict'
import { lookup } from 'node:dns/promises'
import { readFile } from 'node:fs/promises'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'

if (process.env.RUNNER_ENVIRONMENT !== 'github-hosted' || process.platform !== 'win32' ||
    !process.env.GITHUB_REF?.startsWith('refs/heads/ci/trial/')) throw Error('Hosted trial only')
const [version, port, trialVersion] = process.argv.slice(2)
const { address } = await lookup('localhost', { family: 4 })
assert(address.startsWith('127.'))
const prefs = join(process.env.APPDATA, 'pw.hue2.app', 'performance.json')
const settings = async () => JSON.parse(await readFile(prefs, 'utf8'))
const old = await settings()
const trial = version === trialVersion
const enabled = { color: true, duck: true, duck_target: 'ribbon', looks: true }
const legacy = { color: true, duck: true, looks: true }
if (port === '39664') assert.equal(old.style, undefined)
if (trial || port === '39663') assert.deepEqual(old.style, legacy)
if (port === '39665') assert.deepEqual(old.style, enabled)

let page
for (let i = 0; i < 120 && !page; i++) {
  await delay(250)
  const tabs = await fetch('http://' + address + ':' + port + '/json/list')
    .then(r => r.json()).catch(() => [])
  page = tabs.find(t => t.type === 'page' && new URL(t.url).hostname === 'tauri.localhost')
}
assert(page, 'Missing installed WebView')
const socket = new WebSocket(page.webSocketDebuggerUrl)
const timeout = setTimeout(() => { throw Error('WebView timeout') }, 30000)
try {
  await new Promise((resolve, reject) => {
    socket.onopen = resolve
    socket.onerror = reject
  })
  await delay(1500)
  // Re-save the same lead time via the normal UI command. This serializes
  // the preferences actually loaded by each installed version.
  const expression = `(async () => {
    const invoke = window.__TAURI_INTERNALS__.invoke
    const v = await invoke('stage_view')
    if (!['setup-sound','setup-nosound'].includes(v.screen)) throw Error('Unexpected screen')
    await invoke('stage_action', {action:{ahead:67}})
    return [v.setup.cap, v.setup.low, v.setup.ahead_ms, v.blackout]
  })()`
  const reply = await new Promise(resolve => {
    socket.onmessage = e => {
      const data = JSON.parse(e.data)
      if (data.id === 1) resolve(data.result)
    }
    socket.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate',
      params: { expression, awaitPromise: true, returnByValue: true } }))
  })
  assert(!reply.exceptionDetails, 'Preferences command failed')
  assert.deepEqual(reply.result.value, [73, true, 67, true])
  const saved = await settings()
  if (trial) {
    assert.deepEqual(saved, { ...old, style: enabled })
    console.log('All previous fields preserved, new switches enabled')
  } else if (port === '39664' || port === '39665') {
    assert.deepEqual(saved, { ...old, style: legacy })
    console.log('Previous trial kept boolean duck and all other settings')
  } else {
    const { style, ...previous } = old
    for (const [key, value] of Object.entries(previous)) assert.deepEqual(saved[key], value)
    assert.equal(saved.style, undefined)
  }
  console.log('Loaded and persisted original settings on', version)
} finally {
  clearTimeout(timeout)
  socket.close()
}
