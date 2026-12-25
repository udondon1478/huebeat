import { spawn } from 'node:child_process'
import { mkdtemp, readFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const [chrome, base, ...options] = process.argv.slice(2)
if (!chrome || !base) throw new Error('Usage: node ui-tests/soak.mjs <Chrome executable> <local Vite URL> [--retained] [--warm]')
const url = new URL('/ui-tests/?soak&tick', base)
if (!['localhost', '127.0.0.1', '[::1]'].includes(url.hostname)) throw new Error('Use a loopback Vite server')
const flags = []
if (options.includes('--retained')) {
  flags.push('--js-flags=--expose-gc')
  url.searchParams.set('retained', '')
}
const warm = options.includes('--warm')
if (warm) url.searchParams.set('warm', '')
const profile = await mkdtemp(join(tmpdir(), 'huebeat-ui-soak-'))
const child = spawn(chrome, [
  '--headless=new', '--disable-background-timer-throttling', '--disable-renderer-backgrounding',
  '--disable-backgrounding-occluded-windows', '--enable-precise-memory-info', '--disable-background-networking',
  ...flags, '--remote-debugging-port=0', '--user-data-dir=' + profile, '--window-size=1440,900', url.href,
], { windowsHide: true, stdio: 'ignore' })

let socket
try {
  let port
  for (let attempt = 0; !port && attempt < 100; attempt++) {
    if (child.exitCode !== null) throw new Error('Chrome exited during startup')
    port = (await readFile(join(profile, 'DevToolsActivePort'), 'utf8').catch(() => '')).split('\n')[0]
    if (!port) await sleep(100)
  }
  const tabs = await fetch('http://127.0.0.1:' + port + '/json/list').then(response => response.json())
  const tab = tabs.find(entry => entry.type === 'page' && entry.url === url.href) ?? tabs.find(entry => entry.type === 'page')
  if (!tab) throw new Error('Chrome did not open the test page')
  socket = new WebSocket(tab.webSocketDebuggerUrl)
  await new Promise((resolve, reject) => {
    socket.addEventListener('open', resolve, { once: true })
    socket.addEventListener('error', reject, { once: true })
  })
  let id = 0
  function evaluate(expression) {
    const command = ++id
    return new Promise(resolve => {
      const receive = event => {
        const message = JSON.parse(event.data)
        if (message.id !== command) return
        socket.removeEventListener('message', receive)
        resolve(message.result?.result?.value)
      }
      socket.addEventListener('message', receive)
      socket.send(JSON.stringify({ id: command, method: 'Runtime.evaluate', params: { expression, returnByValue: true } }))
    })
  }
  const start = performance.now()
  const timeout = warm ? 245_000 : 215_000
  while (performance.now() - start < timeout) {
    const result = await evaluate('window.huebeatResult')
    if (result) {
      process.stdout.write(JSON.stringify(result, null, 2) + '\n')
      const value = result.value
      if (!result.passed || value.telemetryEvents / (value.elapsedMs / 1000) < 24 || value.p95Ms > 100) process.exitCode = 1
      break
    }
    if (performance.now() - start > timeout - 5000) throw new Error('UI soak timed out')
    await sleep(5000)
  }
} finally {
  if (socket?.readyState === WebSocket.OPEN) {
    socket.send(JSON.stringify({ id: 9999, method: 'Browser.close' }))
    socket.close()
    await sleep(300)
  }
  if (child.exitCode === null) child.kill()
}
