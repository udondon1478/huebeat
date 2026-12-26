import { invoke } from '@tauri-apps/api/core'
import { Trial } from './v2/trial/Trial'
import { useEffect, useRef, useState } from 'react'
import type { AnalysisDetail, Area, BridgeStatus, ChannelPair, Device, Discovery, Input, Lamp, Position, SettingsPatch, SetupEvent, Trust } from './ipc/types'
import { displayInterval, type Console } from './useConsole'
import { inputSelected } from './show'
import { Faults, RestorePanel } from './status'
import { lampPosition, Room } from './Room'
import fontLicense from './assets/fonts/OFL.txt?url'

const bands = ['低音', '中低音', '中高音', '高音']
const bandIds = ['low', 'low_mid', 'high_mid', 'high']
const initialInput: Input = { kind: 'line', device_id: null, channels: null }
const setupSteps = [
  ['setup-input', '音'], ['setup-bridge', 'ブリッジ'], ['setup-area', 'エリア'],
  ['setup-layout', '配置'], ['setup-start', '開始'],
] as const
const setupText = {
  discovering: 'ブリッジを検索中', checking: 'ブリッジを確認中',
  waiting_for_button: 'ブリッジのボタンを押してください', loading_areas: 'エリアを取得中', idle: '',
}

export function Setup({ console, side, perform }: {
  console: Console; side: 'left' | 'right'; perform: () => void
}) {
  const { request, run, transport, report, refreshSettings, monitorInput, settings, setSettings, area, setArea } = console
  const saved = settings?.settings
  const [devices, setDevices] = useState<Device[]>([])
  const [diagnostic, setDiagnostic] = useState<string>()
  const [bridges, setBridges] = useState<BridgeStatus[]>([])
  const [areas, setAreas] = useState<Area[]>([])
  const [discoveries, setDiscoveries] = useState<Discovery[]>([])
  const [bridgeSelection, setBridgeSelection] = useState<string>()
  const [ip, setIp] = useState('')
  const [addressOpen, setAddressOpen] = useState(false)
  const [moveBridge, setMoveBridge] = useState(false)
  const [pairAgain, setPairAgain] = useState(false)
  const [forgetBridge, setForgetBridge] = useState<string>()
  const [trust, setTrust] = useState<Trust>()
  const [trustBridge, setTrustBridge] = useState<string>()
  const [accepted, setAccepted] = useState(false)
  const [operation, setOperation] = useState<SetupEvent['stage']>('idle')
  const operationId = useRef<string | undefined>(undefined)
  const [input, setInput] = useState<Input>()
  const [lampId, setLampId] = useState<string>()
  const [position, setPosition] = useState<Position>()
  const [role, setRole] = useState<string>()
  const [processing, setProcessing] = useState(false)
  const [monitoring, setMonitoring] = useState(false)
  const [discoverDone, setDiscoverDone] = useState(false)
  const [retryPatch, setRetryPatch] = useState<SettingsPatch>()
  const [repair, setRepair] = useState<'settings' | 'bridges' | 'restore'>()
  const currentInput = input ?? saved?.input ?? initialInput
  const device = currentInput.kind === 'synthetic' ? undefined : devices.find(d => d.id === currentInput.device_id)
  const pairs: ChannelPair[] = []
  if (device?.channels.length === 1) pairs.push([device.channels[0].index, device.channels[0].index])
  for (let i = 0; device && i + 1 < device.channels.length; i += 2) {
    pairs.push([device.channels[i].index, device.channels[i + 1].index])
  }
  const output = saved?.target
  const bridgeId = bridgeSelection ?? (output?.kind === 'hue' ? output.bridge_id : bridges[0]?.bridge.id ?? '')
  const selectedBridge = bridges.find(item => item.bridge.id === bridgeId)
  const areaId = output?.kind === 'hue' && output.bridge_id === bridgeId ? output.area_id : ''
  const target = console.snapshot?.target
  const sessionArea = target?.kind === 'hue' && target.bridge_id === bridgeId ? console.snapshot?.area : null
  const chosenArea = area?.id === areaId ? area : areas.find(candidate => candidate.id === areaId)
    ?? (sessionArea?.id === areaId ? sessionArea : undefined)
  const selectedLamp = chosenArea?.lamps.find(lamp => lamp.id === lampId) ?? chosenArea?.lamps[0]
  const snapshot = console.snapshot
  const active = Boolean(snapshot?.session_id)
  const corrupt = snapshot?.faults.some(fault => fault.code === 'settings_corrupt') ||
    Object.values(console.faults).some(fault => fault.code === 'settings_corrupt')
  const locked = processing || operation !== 'idle' || active || !settings || corrupt
  const repairable = [
    ...(snapshot?.faults.some(fault => fault.code === 'settings_corrupt') ? ['settings' as const] : []),
    ...(console.faults.v1_list_saved_bridges?.code === 'settings_corrupt' ? ['bridges' as const] : []),
    ...(snapshot?.output_state === 'restore_pending' && !snapshot.restore ? ['restore' as const] : []),
  ]
  const repairNames = { settings: 'アプリ設定', bridges: '保存済みブリッジ一覧', restore: '照明の復元記録' }
  const monitor = console.telemetry?.monitor_id ? console.telemetry.meter : undefined
  const monitorId = console.monitor?.id
  const [detail, setDetail] = useState<AnalysisDetail>()

  useEffect(() => {
    if (!monitorId) return
    let alive = true
    let latest: AnalysisDetail | undefined
    const sub = transport.subscribe('huebeat:v1:analysis_detail', value => {
      if (value.monitor_id === monitorId) latest = value
    })
    void sub.then(() => {
      if (alive) void request('v1_subscribe_analysis_detail', { enabled: true })
    }).catch(() => {})
    const timer = window.setInterval(() => setDetail(latest), displayInterval)
    return () => {
      alive = false
      window.clearInterval(timer)
      void sub.then(unlisten => unlisten()).catch(() => {})
      void request('v1_subscribe_analysis_detail', { enabled: false })
    }
  }, [monitorId, request, transport])

  useEffect(() => {
    let alive = true
    void request('v1_list_inputs', {}).then(value => { if (value && alive) setDevices(value) })
    void request('v1_list_saved_bridges', {}).then(value => { if (value && alive) setBridges(value) })
    const sub = transport.subscribe('huebeat:v1:setup', value => {
      if (value.operation_id === operationId.current && alive) {
        setOperation(value.stage)
        if (value.fault) report('setup-event', value.fault)
      }
    })
    void sub.catch(() => {})
    return () => { alive = false; void sub.then(unlisten => unlisten()).catch(() => {}) }
  }, [request, transport, report])

  async function save(patch: SettingsPatch) {
    if (!settings || corrupt) return false
    setProcessing(true)
    try {
      const result = await request('v1_update_settings', { expected_rev: settings.revision, patch, persist: true })
      if (result) {
        setSettings(result)
        setRetryPatch(undefined)
        return true
      }
      setRetryPatch(patch)
      await refreshSettings()
      return false
    } finally { setProcessing(false) }
  }

  async function stopMonitor() {
    if (console.monitor) await monitorInput(null)
  }

  async function withOperation<T>(stage: SetupEvent['stage'], invoke: (id: string) => Promise<T>) {
    const id = crypto.randomUUID()
    operationId.current = id
    report('setup-event')
    setProcessing(true)
    setOperation(stage)
    try { return await invoke(id) }
    finally {
      operationId.current = undefined
      setOperation('idle')
      setProcessing(false)
    }
  }

  const [loaded, setLoaded] = useState<string>()
  const attempted = useRef<string | undefined>(undefined)
  const registered = selectedBridge && selectedBridge.health !== 'legacy'
  function clearWarnings() {
    for (const key of ['setup-event', 'v1_check_bridge', 'v1_confirm_bridge_trust', 'v1_pair_bridge', 'v1_probe_bridge', 'v1_list_areas', 'v1_forget_bridge']) report(key)
    setLoaded(undefined)
    attempted.current = undefined
  }
  useEffect(() => {
    if (registered && !locked && attempted.current !== bridgeId) {
      attempted.current = bridgeId
      void loadAreas(bridgeId)
    }
  }, [registered, locked, bridgeId])

  async function loadAreas(id: string) {
    const options = await withOperation('loading_areas', operation_id => request('v1_list_areas', { operation_id, bridge_id: id }))
    if (options) {
      setLoaded(id)
      setAreas(options)
      setArea(options.find(item => item.id === areaId))
    }
  }

  async function chooseInput(next: Input) {
    setInput(next)
    await stopMonitor()
    await save({ input: next })
  }

  async function start() {
    if (!saved || !output || !canStart || locked) return
    setProcessing(true)
    try {
      await stopMonitor()
      await run('v1_start', { input: saved.input, target: output })
      if (console.latest.current?.session_id) perform()
    } finally { setProcessing(false) }
  }

  function editPosition(lamp: Lamp, next: Position) {
    setLampId(lamp.id)
    setPosition(next)
  }

  async function saveLamp(lamp: Lamp, reset = false) {
    if (!saved || !chosenArea || output?.kind !== 'hue') return
    const ref = { bridge_id: output.bridge_id, area_id: chosenArea.id, lamp_id: lamp.id }
    const matches = (entry: typeof saved.layout.lamps[number]) =>
      entry.ref.bridge_id === ref.bridge_id && entry.ref.area_id === ref.area_id && entry.ref.lamp_id === ref.lamp_id
    const previous = saved.layout.lamps.find(matches)
    const others = saved.layout.lamps.filter(entry => !matches(entry))
    const next = reset ? others : [...others, {
      ref, position_override: position ?? previous?.position_override ?? null,
      role: role === '' ? null : role ?? previous?.role ?? null,
    }]
    if (await save({ layout: { lamps: next } })) { setPosition(undefined); setRole(undefined) }
  }

  const overlayLamps = chosenArea?.lamps.map(lamp => {
    const override = saved?.layout.lamps.find(entry => entry.ref.bridge_id === bridgeId &&
      entry.ref.area_id === chosenArea.id && entry.ref.lamp_id === lamp.id)
    return {
      ...lamp, position: lamp.id === selectedLamp?.id && position ? position : override?.position_override ?? lamp.position,
      role: override?.role ?? lamp.role,
    }
  }) ?? []
  const shownLamp = overlayLamps.find(lamp => lamp.id === selectedLamp?.id)
  const location = shownLamp ? lampPosition(shownLamp) ?? [0, 0, 0] : [0, 0, 0]
  const inputReady = Boolean(saved && inputSelected(saved.input))
  const simulationInput = currentInput.kind === 'synthetic'
  const simulationReady = output?.kind === 'sim' && saved?.input.kind === 'synthetic'
  const areaReady = chosenArea?.availability === 'available'
  const layoutReady = Boolean(chosenArea?.lamps.length && overlayLamps.every(lampPosition) && !position && role === undefined)
  const canStart = inputReady && !snapshot?.restore &&
    (output?.kind === 'hue' && saved?.input.kind !== 'synthetic' ? areaReady : simulationReady)
  const nextStep = !inputReady ? 0 : simulationReady ? 4 : simulationInput ? 2 : !registered ? 1 : !areaReady ? 2 : !layoutReady ? 3 : 4
  const nextInstructions = ['入力機器とチャンネル対を選びます。', '照明を使うブリッジを探します。',
    '演奏に使うエリアを選びます。', '灯具を選んで配置を確認します。', '準備がそろいました。']
  const meterStatus = monitor?.clipping ? '音割れ' : monitor?.input_state === 'signal' ? '信号あり'
    : monitor?.input_state === 'lost' ? '入力切れ' : monitor?.input_state === 'silent' ? '無音'
    : monitorId || monitoring ? '確認中' : '確認前'
  const globalBlackout = saved?.keyboard.some(binding => binding.action === 'blackout' && binding.scope === 'global') ?? false

  const [trial,setTrial]=useState<Area>()
  if(trial && output) return <Trial console={console} target={output} area={trial} exit={()=>setTrial(undefined)}/>
  return <main className={'setup' + (areaReady ? ' area-ready' : '')}>
    <header className="setup-header">
      <h1>準備</h1>
      <button disabled={locked || !output || (output.kind==='hue' && !areaReady)}
        onClick={()=>setTrial(chosenArea??{id:'sim',name:'',availability:'available',lamps:[]})}>光り方を試す</button>
      <button onClick={() => void invoke<string>('save_diagnostics', { warnings: console.warnings.current })
        .then(path => setDiagnostic('保存先 ' + path), () => setDiagnostic('診断を保存できませんでした。'))}>診断を保存</button>
      <span>{active ? 'セッション実行中' : snapshot?.restore ? '演奏を開始できません' : canStart ? '演奏を開始できます' : '音声入力とエリアを選んでください'}</span>
      <button onClick={() => {
        if (console.monitor) void monitorInput(null)
        perform()
      }}>演奏画面</button>
      {active
        ? <button onClick={() => void run('v1_stop', {})} disabled={snapshot?.state === 'stopping'}>停止</button>
        : <button id="setup-start" className="start" onClick={() => void start()} disabled={!canStart || locked}>演奏をはじめる</button>}
    </header>
    {diagnostic && <p role="status" style={{overflowWrap: "anywhere"}}>{diagnostic}</p>}
    <nav className="setup-progress" aria-label="準備の手順">
      <ol>{setupSteps.map(([id, label], index) => <li key={id}>
        <a href={'#' + id} aria-current={index === nextStep ? 'step' : undefined}>
          <span>{index + 1}</span> {simulationInput && index === 2 ? '出力先' : label}<small>{index === 4 && snapshot?.restore ? '保留' : index === nextStep ? '次へ'
            : simulationInput && (index === 1 || index === 3) ? '省略'
            : index < nextStep ? '準備済み' : '未完了'}</small>
        </a>
      </li>)}</ol>
      <p>{active ? 'セッションを停止すると準備を変更できます。'
        : snapshot?.restore ? '照明の復元を再試行するか、未復元を了承して閉じてください。'
        : simulationInput && nextStep === 2 ? '模擬出力を選びます。' : nextInstructions[nextStep]}</p>
    </nav>
    <Faults console={console}/>
    <RestorePanel console={console}/>
    {!active && !repair && repairable.map(kind =>
      <button key={kind} onClick={() => setRepair(kind)}>{repairNames[kind]}を修復</button>
    )}
    {!active && repair && <section role="group" aria-label="修復の確認">
      <p>{repairNames[repair]}の壊れたファイルを退避し、その項目を初期状態に戻します。</p>
      <button disabled={processing} onClick={async () => {
        setProcessing(true)
        try {
          if (await request('v1_repair_files', { kind: repair, confirmed: true })) {
            if (repair === 'settings') {
              const next = await request('v1_get_settings', {})
              if (next) setSettings(next)
              setInput(undefined)
            }
            if (repair === 'bridges') setBridges(await request('v1_list_saved_bridges', {}) ?? [])
            setRepair(undefined)
          }
        } finally {
          setProcessing(false)
        }
      }}>確認して修復</button>
      <button disabled={processing} onClick={() => setRepair(undefined)}>取消</button>
    </section>}
    {settings?.dirty && <p role="status">設定に保存されていない変更があります。</p>}
    {(retryPatch || settings?.dirty) && <button disabled={locked} onClick={() => void save(retryPatch ?? {})}>保存を再試行</button>}
    <div className="setup-grid">
      <div className="setup-options">
        <section id="setup-input" className="setup-step">
          <h2>音の入口</h2>
          <label>入力機器<select disabled={locked || monitoring} value={currentInput.kind === 'synthetic' ? 'synthetic' :
            currentInput.device_id ?? (currentInput.kind === 'loopback' ? 'loopback-default' : '')}
            className={nextStep === 0 && !device ? 'next-control' : undefined}
            onChange={event => {
              const value = event.currentTarget.value
              const selected = devices.find(item => item.id === value)
              const next: Input = value === 'synthetic' ? { kind: 'synthetic', fixture: 'click' } :
                { kind: selected?.kind ?? (value === 'loopback-default' ? 'loopback' : 'line'), device_id: selected?.id ?? null, channels: null }
              void chooseInput(next)
            }}>
            <option value="">機器を選択</option>
            <option value="synthetic">模擬入力（クリック）</option>
            {currentInput.kind !== 'synthetic' && currentInput.device_id && !device &&
              <option value={currentInput.device_id}>保存済みの機器が見つかりません</option>}
            {devices.map(item => <option key={item.id} value={item.id}>{item.label}（{item.kind === 'line' ? 'ライン' : 'ループバック'}）</option>)}
            <option value="loopback-default">既定の再生機器（ループバック）</option>
          </select></label>
          <label>チャンネル対<select disabled={locked || monitoring || !pairs.length} className={nextStep === 0 && device ? 'next-control' : undefined} value={currentInput.kind === 'synthetic' ? '' : currentInput.channels?.join(',') ?? ''}
            onChange={event => {
              if (currentInput.kind === 'synthetic') return
              const pair = pairs.find(candidate => candidate.join(',') === event.currentTarget.value)
              void chooseInput({ ...currentInput, channels: pair ?? null })
            }}>
            <option value="">{currentInput.kind === 'loopback' ? '先頭のチャンネル' : 'チャンネルを選択'}</option>
            {pairs.map(pair => <option key={pair.join(',')} value={pair.join(',')}>{pair[0] + 1}–{pair[1] + 1}</option>)}
          </select></label>
          <div className="input-meter">
          <div className="input-level">
            <div><span>入力レベル</span><strong>{monitor?.rms_dbfs?.toFixed(1) ?? '—'} <small>dBFS</small></strong></div>
            <p className="meter-state" data-clipping={monitor?.clipping || undefined} role="status">{meterStatus}</p>
          </div>
          <meter className="overall-meter" aria-label="入力レベル dBFS" min={-60} max={0}
            value={Math.max(-60, Math.min(0, monitor?.rms_dbfs ?? -60))}/>
          <div className="meter-bands">
            {bands.map((band, index) => {
              const current = monitorId && detail?.monitor_id === monitorId ? detail : undefined
              const flux = current?.band_flux[index] ?? 0
              const threshold = current?.band_threshold[index] ?? 0
              const max = current ? Math.max(.0001, flux, threshold, current.band_flux_max[index]) : 1
              return <div key={band}>
                <span className="meter-track">
                  <meter aria-label={band} min={0} max={max} value={current ? flux : monitor?.energy[index] ?? 0}/>
                  {current && <i aria-hidden="true" style={{ bottom: 100 * threshold / max + '%' }}/>}
                </span>
                <span>{band}</span>
              </div>
            })}
          </div>
          </div>
          <div className="button-row">
            <button disabled={locked || monitoring || !inputSelected(currentInput)} onClick={() => {
              setMonitoring(true)
              void monitorInput(console.monitor ? null : currentInput).finally(() => setMonitoring(false))
            }}>{console.monitor ? '入力確認を終了' : '入力を確認'}</button>
            <button disabled={locked} onClick={() => void request('v1_list_inputs', {}).then(value => { if (value) setDevices(value) })}>機器を更新</button>
          </div>
        </section>
        <section id="setup-bridge" className="setup-step">
          <h2>Hueブリッジ</h2>
          <p className="indicator" role="status">{setupText[operation] || (selectedBridge?.health === 'reachable' ? '接続済み' :
            selectedBridge?.health === 'unreachable' ? '通信断' : selectedBridge?.health === 'trust_changed' ? '指紋が変わりました' :
            selectedBridge?.health === 'legacy' ? '再登録が必要' : selectedBridge ? '登録済み · 接続未確認' : '未接続')}</p>
          {bridges.length > 0 && <label>ブリッジ<select disabled={locked} value={bridgeId}
            onChange={event => { clearWarnings(); setBridgeSelection(event.currentTarget.value); setPairAgain(false); setAreas([]); setArea(undefined); setTrust(undefined) }}>
            <option value="">ブリッジを選択</option>
            {bridges.map(item => <option key={item.bridge.id} value={item.bridge.id}>{item.bridge.label} · {item.bridge.ip}</option>)}
          </select></label>}
          <div className="button-row">
            <button className={nextStep === 1 && !addressOpen && !discoveries.length ? 'next-control' : undefined} disabled={locked} onClick={() => void withOperation('discovering', operation_id =>
              request('v1_discover_bridges', { operation_id })).then(items => {
                if (items) { setDiscoveries(items); setDiscoverDone(true) }
              })}>ブリッジを探す</button>
            {bridgeId && <button disabled={locked} onClick={() => void withOperation('checking', operation_id =>
              request('v1_check_bridge', { operation_id, bridge_id: bridgeId })).then(value => {
                setBridges(list => list.map(item => item.bridge.id === bridgeId ? value ?? { ...item, health: item.health === 'legacy' ? 'legacy' : 'unchecked' } : item))
              })}>接続を確認</button>}
          </div>
          {selectedBridge && (forgetBridge === bridgeId ? <div role="group" aria-label="登録削除の確認">
            <p>保存済みの登録を削除します。再接続にはペアリングが必要です。</p>
            <button disabled={locked} onClick={async () => {
              const result = await transport.call('v1_forget_bridge', { bridge_id: bridgeId })
              report('v1_forget_bridge', result.ok ? undefined : result.error)
              if (!result.ok) return
              setBridges(list => list.filter(item => item.bridge.id !== bridgeId))
              clearWarnings(); setBridgeSelection('')
              setAreas([])
              setArea(undefined)
              setForgetBridge(undefined)
              if (output?.kind === 'hue' && output.bridge_id === bridgeId) await save({ target: null })
            }}>確認して登録を削除</button>
            <button onClick={() => setForgetBridge(undefined)}>取消</button>
          </div> : <button disabled={locked} onClick={() => setForgetBridge(bridgeId)}>登録を削除</button>)}
          {discoverDone && !discoveries.length && <p>ブリッジが見つかりませんでした。</p>}
          {discoveries.map(item => <button className={nextStep === 1 && !addressOpen ? 'next-control' : undefined} key={item.ip} disabled={locked} onClick={() => {
            setIp(item.ip)
            setAddressOpen(true)
          }}>{item.label} · {item.ip}</button>)}
          <button className="text-button" aria-expanded={addressOpen} onClick={() => {
            if (!addressOpen && selectedBridge) setIp(selectedBridge.bridge.ip)
            setAddressOpen(value => !value)
          }}>{selectedBridge ? '指紋の確認・ペアリング' : 'IPアドレスで追加'}</button>
          {addressOpen && <div>
          <p className="trust-help">指紋はブリッジを識別するための文字列です。手元のブリッジであることを確かめてから登録すると、別の機器への接続を防げます。</p>
          <label>ブリッジのIPアドレス<input disabled={locked} value={ip} placeholder="192.0.2.10"
            onChange={event => { setIp(event.currentTarget.value); setTrust(undefined) }}/></label>
          <button className={nextStep === 1 && !trust ? 'next-control' : undefined} disabled={locked || !ip.trim()} onClick={() => {
            setAccepted(false)
            setTrust(undefined)
            setTrustBridge(!pairAgain && selectedBridge && (moveBridge || selectedBridge.bridge.ip === ip.trim())
              ? selectedBridge.bridge.id : undefined)
            void withOperation('checking', operation_id => request('v1_probe_bridge', { operation_id, ip: ip.trim() })).then(setTrust)
          }}>指紋を取得</button>
          {selectedBridge && selectedBridge.bridge.ip === ip.trim() &&
            <label><input type="checkbox" checked={pairAgain} disabled={locked}
              onChange={event => { setPairAgain(event.target.checked); setTrust(undefined) }}/>
              選択したブリッジをペアリングし直す
            </label>}
          {selectedBridge && selectedBridge.bridge.ip !== ip.trim() &&
            <label><input type="checkbox" checked={moveBridge} disabled={locked}
              onChange={event => { setMoveBridge(event.target.checked); setTrust(undefined) }}/>
              選択中のブリッジのアドレスを更新
            </label>}
          {trust && <div className="trust">
            <strong>SHA-256 指紋</strong><code>{trust.fingerprint_sha256}</code>
            <label className="check"><input type="checkbox" checked={accepted} disabled={locked} onChange={e => setAccepted(e.currentTarget.checked)}/>
              {trust.ip} のブリッジの指紋を確認しました</label>
            <p>{trustBridge ? '確認した指紋を登録します。' : 'ブリッジ本体のボタンを押してからペアリングします。'}</p>
            <button className="next-control" disabled={locked || !accepted} onClick={() => void withOperation(trustBridge ? 'checking' : 'waiting_for_button', async operation_id => {
              const args = { operation_id, probe_id: trust.probe_id, accepted_sha256: trust.fingerprint_sha256 }
              const replace = pairAgain && selectedBridge?.bridge.ip === trust.ip
              const bridge = trustBridge ? await request('v1_confirm_bridge_trust', { ...args, bridge_id: trustBridge })
                : await request('v1_pair_bridge', replace ? { ...args, replace_bridge_id: bridgeId } : args)
              if (bridge) {
                setPairAgain(false)
                setTrust(undefined)
                clearWarnings()
                setAreas([])
                setArea(undefined)
                attempted.current = bridge.id
                setBridgeSelection(bridge.id)
                setBridges(list => [...list.filter(item => item.bridge.id !== bridge.id && item.bridge.id !== trustBridge), { bridge, health: 'reachable', checked_at_ms: null }])
                const result = await request('v1_list_areas', { operation_id, bridge_id: bridge.id })
                if (result) { setLoaded(bridge.id); setAreas(result); setArea(result.find(item => item.id === areaId)) }
              }
            })}>{trustBridge ? '指紋を登録' : 'ペアリング'}</button>
          </div>}
          </div>}
        </section>
        <section id="setup-area" className="setup-step">
          <h2>{simulationInput ? '出力先' : 'エリア'}</h2>
          {!bridgeId && !simulationInput && <p>ブリッジを登録するとエリアを選べます。</p>}
          {bridgeId && <>
            {loaded === bridgeId && !areas.length && <p>Hue アプリでエリアを作ってください。</p>}
            <label>エンターテインメントエリア<select className={nextStep === 2 && areas.length ? 'next-control' : undefined} disabled={locked || !areas.length} value={areaId}
              onChange={event => {
                const chosen = areas.find(item => item.id === event.currentTarget.value)
                if (chosen) void save({ target: { kind: 'hue', bridge_id: bridgeId, area_id: chosen.id } }).then(ok => {
                  if (ok) { setArea(chosen); setLampId(undefined); setPosition(undefined); setRole(undefined) }
                })
              }}>
              <option value="">エリアを選択</option>
              {areaId && !areas.some(item => item.id === areaId) && <option value={areaId}>
                {chosenArea ? chosenArea.name + '（' + chosenArea.lamps.length + '灯）' : '保存済みのエリア'}
              </option>}
              {areas.map(item => <option key={item.id} value={item.id}>{item.name}（{item.lamps.length}灯）{item.availability === 'busy' ? ' · 使用中' : ''}</option>)}
            </select></label>
            <div className="button-row">
              <button className={nextStep === 2 && !areas.length ? 'next-control' : undefined} disabled={locked} onClick={() => void loadAreas(bridgeId)}>エリアを更新</button>
              <button disabled={locked || chosenArea?.availability !== 'available' || Boolean(snapshot?.restore || snapshot?.blackout)}
                onClick={() => {
                  if (output?.kind !== 'hue') return
                  setProcessing(true)
                  void run('v1_test_pattern', { target: output, pattern: { kind: 'rainbow' }, duration_ms: 3000 })
                    .finally(() => setProcessing(false))
                }}>全灯をテスト</button>
            </div>
          </>}
          {currentInput.kind === 'synthetic' && <label>出力先<select
            className={output?.kind !== 'sim' ? 'next-control' : undefined} disabled={locked} value={output?.kind === 'sim' ? 'sim' : ''}
            onChange={event => {
              if (event.currentTarget.value === 'sim') void save({ target: { kind: 'sim' } })
            }}>
            <option value="" disabled>出力先を選択</option>
            <option value="sim">模擬出力</option>
          </select></label>}
        </section>
        <section>
          <h2>おだやか出力</h2>
          <label className="check"><input type="checkbox" disabled={locked} checked={saved?.output.low_stimulation ?? true}
            onChange={event => saved && void save({ output: { ...saved.output, low_stimulation: event.currentTarget.checked } })}/>おだやか出力を使う</label>
          <p>明滅を控え、照明の変化をおだやかにします。</p>
          <label className="check"><input type="checkbox" disabled={locked} checked={saved?.ui.reduce_motion ?? false}
            onChange={event => saved && void save({ ui: { ...saved.ui, master_side: side, reduce_motion: event.currentTarget.checked } })}/>画面の動きを減らす</label>
        </section>
        <section>
          <h2>マスターと消灯の位置</h2>
          <div className="button-row">{(['left', 'right'] as const).map(value =>
            <button key={value} aria-pressed={side === value} disabled={locked}
              onClick={() => saved && void save({ ui: { ...saved.ui, master_side: value } })}>{value === 'left' ? '左' : '右'}</button>)}</div>
          <label className="check"><input type="checkbox" disabled={locked} checked={globalBlackout}
            onChange={event => {
              if (!saved) return
              const keyboard = saved.keyboard.filter(binding => binding.action !== 'blackout' || binding.scope !== 'global')
              if (event.currentTarget.checked) keyboard.push({ action: 'blackout', chord: 'Ctrl+Shift+B', scope: 'global' })
              void save({ keyboard })
            }}/>別アプリの操作中も消灯キーを使う（Ctrl+Shift+B）</label>
        </section>
      </div>
      <section className="layout" id="setup-layout">
        <header><div><h2>灯具の配置</h2><p>DJの位置から見た正面。低い灯は低音、高い灯は高音に反応します。</p></div>
          {selectedLamp && <button disabled={locked} onClick={() => void saveLamp(selectedLamp, true)}>Hueの配置に戻す</button>}
        </header>
        <Room lamps={overlayLamps} frames={snapshot?.mode?.kind === 'test' && snapshot.output_state === 'ready' &&
          snapshot.armed && !snapshot.blackout ? console.telemetry?.lamps ?? [] : []}
          selected={shownLamp?.id} onSelect={lamp => {
            if (lamp.id !== shownLamp?.id) { setLampId(lamp.id); setPosition(undefined); setRole(undefined) }
          }} onMove={locked ? undefined : editPosition}>
          <span className="ceiling">天井</span><span className="floor-label">床</span>
          {!chosenArea && <p className="room-empty">エリアを選ぶと灯具を配置できます</p>}
          {chosenArea && !overlayLamps.length && <p className="room-empty">エリアに灯具がありません</p>}
        </Room>
        {shownLamp && selectedLamp && <div className="lamp-editor">
          <div><h3>{shownLamp.name}</h3><p>{lampPosition(shownLamp) ? '配置済み' : '配置未設定'}</p>
            <label>灯具を選択<select value={shownLamp.id} onChange={event => {
              setLampId(event.currentTarget.value); setPosition(undefined); setRole(undefined)
            }}>{overlayLamps.map(lamp => <option value={lamp.id} key={lamp.id}>{lamp.name}</option>)}</select></label>
          </div>
          <div>
            <label>左右<input type="range" min={-1} max={1} step={0.01} value={location[0]} disabled={locked}
              onChange={e => editPosition(shownLamp, [e.currentTarget.valueAsNumber, location[1], location[2]])}/></label>
            <label>高さ<input type="range" min={-1} max={1} step={0.01} value={location[2]} disabled={locked}
              onChange={e => editPosition(shownLamp, [location[0], location[1], e.currentTarget.valueAsNumber])}/></label>
            <label>反応する音<select disabled={locked} value={role ?? shownLamp.role ?? ''} onChange={e => setRole(e.currentTarget.value)}>
              <option value="">高さから自動</option>
              {bandIds.map((id, i) => <option key={id} value={id}>{bands[i]}</option>)}
            </select></label>
          </div>
          <div className="lamp-actions">
            <button disabled={locked || (!position && role === undefined)} onClick={() => void saveLamp(selectedLamp)}>配置を保存</button>
            <button disabled={locked || chosenArea?.availability !== 'available' || Boolean(snapshot?.restore || snapshot?.blackout)}
              onClick={() => {
                if (output?.kind !== 'hue') return
                setProcessing(true)
                void run('v1_test_pattern', { target: output, pattern: { kind: 'identify', lamp_id: shownLamp.id }, duration_ms: 1500 })
                  .finally(() => setProcessing(false))
              }}>この灯だけ光らせる</button>
          </div>
        </div>}
      </section>
    </div>
    <footer className="font-license"><a href={fontLicense} target="_blank" rel="noreferrer">LINE Seed JP ライセンス</a></footer>
  </main>
}
