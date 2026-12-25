import { createRoot } from 'react-dom/client'
import { App } from '../src/App'
import { mockTransport } from './mock'
import { checkInteractions, checkSetup, checkSustained } from './checks'

const params = new URLSearchParams(location.search)
const scenario = params.get('scenario') ?? 'normal'
const mock = mockTransport(scenario, params.has('tick'), !params.has('soak'))
const setup = ['first', 'progress', 'configured', 'error'].includes(scenario)
Object.assign(window, { huebeatTest: mock })
window.addEventListener('pagehide', mock.dispose, { once: true })
createRoot(document.getElementById('root')!).render(<App demo transport={mock.transport} initialPage={setup ? 'setup' : 'performance'}/>)

if (params.has('check') || params.has('soak')) {
  window.setTimeout(() => {
    const result = params.has('soak') ? checkSustained(mock, 180_000, params.has('retained')) : setup ? checkSetup(mock) : checkInteractions(mock)
    void result.then(
      value => Object.assign(window, { huebeatResult: { passed: true, value } }),
      (error: Error) => Object.assign(window, { huebeatResult: { passed: false, error: error.message } }),
    )
  }, params.has('warm') ? 30_000 : 600)
}
