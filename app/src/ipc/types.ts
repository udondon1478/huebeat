export type Id = string
export type RGB = [number, number, number]
export type Position = [number, number, number]
export type Four = [number, number, number, number]
export type Band = 'low' | 'low_mid' | 'high_mid' | 'high'
export type ChannelPair = [number, number]
export type Input = { kind: 'synthetic'; fixture: Id } |
  { kind: 'loopback' | 'line'; device_id: Id | null; channels: ChannelPair | null }
export type Device = { id: Id; label: string; kind: 'loopback' | 'line';
  is_default: boolean; channels: { index: number; label: string }[] }
export type Target = { kind: 'sim' } | { kind: 'hue'; bridge_id: Id; area_id: Id }
export type Discovery = { ip: string; label: string; id: Id | null }
export type Bridge = { id: Id; ip: string; label: string }
export type BridgeHealth = 'legacy' | 'unchecked' | 'checking' | 'reachable' | 'unreachable' | 'trust_changed'
export type BridgeStatus = { bridge: Bridge; health: BridgeHealth; checked_at_ms: number | null }
export type Trust = { probe_id: Id; ip: string; fingerprint_sha256: string; expires_at_ms: number }
export type LampRef = { bridge_id: Id; area_id: Id; lamp_id: Id }
export type Lamp = { id: Id; name: string; archetype: string | null; channels: number[];
  bridge_position: Position | null; position: Position | null; role: Id | null }
export type Area = { id: Id; name: string; availability: 'available' | 'busy' | 'unknown'; lamps: Lamp[] }
export type Delivery = 'not_sent' | 'simulated' | 'sent_unconfirmed' | 'unknown'
export type LampFrame = { lamp_id: Id; channels: { channel_id: number; rgb: RGB }[];
  delivery: Delivery; last_sent_at_ms: number | null }
export type Grid = { source: 'audio' | 'manual' | 'external';
  sync: 'locked' | 'holding' | 'free'; bpm: number | null; confidence: number;
  next_beat_ms: number | null; next_bar_ms: number | null; beat_in_bar: number | null;
  phase: number | null; beats_per_bar: 4 }
export type Palette = { id: Id; name: string; colors: [RGB, RGB, RGB, RGB] }
export type ColorChoice = { kind: 'scene' | 'genre' } | { kind: 'fixed'; palette_id: Id }
export type Effect = 'wash' | 'breathe' | 'pulse' | 'chase' | 'split' | 'build'
export type Group = { kind: 'all' } | { kind: 'lowest'; count: number } | { kind: 'role'; role_id: Id }
export type Scene = { id: Id; name: string; effect: Effect; palette_id: Id; strength: number;
  period_beats: number; group: Group; crossfade_ms: number; builtin: boolean;
  brightness_min: number; brightness_max: number; fade_ms: number; chase_ms: number | null;
  probability: number; bands: Band[] }
export type CueWhen = 'now' | 'beat' | 'bar'
export type Cue = { id: Id; scene_id: Id; when: CueWhen; due_ms: number | null }
export type ScenePreview = { scene_id: Id; steps: { step: number; lamps: LampFrame[] }[] }
export type HoldKind = 'white' | 'strobe'
export type Hold = { kind: HoldKind; hold_id: Id; expires_at_ms: number }
export type HoldAction = { kind: 'hold'; effect: HoldKind; hold_id: Id;
  phase: 'start' | 'refresh' | 'end' }
export type LiveAction = { kind: 'freeze'; enabled: boolean } |
  { kind: 'master'; value: number } | { kind: 'tap' | 'mark_downbeat' | 'rearm' } |
  { kind: 'tempo_override'; bpm: number | null } | { kind: 'tempo_scale'; ratio: 0.5 | 2 } |
  { kind: 'nudge'; delta_ms: number } | { kind: 'latency_offset'; offset_ms: number } |
  { kind: 'color'; choice: ColorChoice } | { kind: 'palette_override'; genre_id: Id | null } |
  { kind: 'cue'; scene_id: Id; when: CueWhen } | { kind: 'cancel_cue' | 'fire_next' } | HoldAction
export type ShortcutAction = 'blackout' | 'stop' | 'fire_next' | 'cancel_cue' | 'freeze' |
  'tap' | 'mark_downbeat' | 'master' | 'white' | 'strobe' |
  { kind: 'scene_pad' | 'color_pad'; slot: number }
export type KeyboardBinding = { action: ShortcutAction; chord: string; scope: 'window' | 'global' }
export type MidiDevice = { id: Id; name: string; available: boolean }
export type MidiTrigger = { kind: 'note' | 'cc'; channel: number; number: number }
export type MidiBinding = { id: Id; device_id: Id; action: ShortcutAction; trigger: MidiTrigger }
export type MidiLearn = { id: Id; device_id: Id; action: ShortcutAction; expires_at_ms: number }
export type AnalyzerSettings = { sensitivity: Four; min_interval_ms: Four; low_only: boolean;
  threshold_mode: 'auto' | 'manual'; manual_threshold: Four; silence_dbfs: number;
  silence_free_ms: number; hold_bars: number; latency_offset_ms: number }
export type OutputSettings = { brightness_limit: number; low_stimulation: boolean;
  general_flashes_per_second: number; red_flashes_per_second: number;
  allow_strobe: boolean; strobe_flashes_per_second: number; strobe_max_hold_ms: number;
  white_max_hold_ms: number; reconnect_window_ms: number; recovery_fade_ms: number }
export type LayoutSettings = { lamps: { ref: LampRef; position_override: Position | null; role: Id | null }[] }
export type ShowSettings = { initial_scene_id: Id; scene_pad_ids: Id[]; color_pad_ids: Id[];
  initial_color: ColorChoice; scenes: Scene[]; palettes: Palette[]; auto_sections: boolean }
export type PublicSettings = { schema_version: 1; input: Input; target: Target | null;
  analyzer: AnalyzerSettings; output: OutputSettings; layout: LayoutSettings;
  show: ShowSettings; keyboard: KeyboardBinding[]; midi: MidiBinding[];
  osc: { target: string | null }; ui: { reduce_motion: boolean; master_side?: 'left' | 'right' } }
export type SettingsPatch = Partial<Omit<PublicSettings, 'schema_version'>>
export type SettingsState = { revision: number; saved_revision: number; dirty: boolean; settings: PublicSettings }
export type Fault = { code: 'invalid_argument' | 'busy' | 'stale_session' | 'stale_revision' |
  'input_lost' | 'bridge_unavailable' | 'area_missing' | 'area_busy' | 'authentication' | 'link_button' |
  'trust_required' | 'trust_changed' | 'stream_failed' | 'restore_pending' | 'save_failed' |
  'settings_corrupt' | 'shortcut_conflict' | 'scene_failed' | 'preview_failed' | 'unsupported' |
  'transport'; source: 'input' | 'hue' | 'session' | 'settings' | 'scene' | 'control';
  retryable: boolean; message: string; lamp_ids: Id[] }
export type Result<T> = { ok: true; value: T } | { ok: false; error: Fault }
export type Restore = { id: Id; target: Extract<Target, { kind: 'hue' }>;
  pending: { lamp_id: Id; name: string; fault: Fault | null }[] }
export type SessionState = 'idle' | 'starting' | 'running' | 'degraded' | 'stopping' | 'faulted'
export type OutputState = 'off' | 'connecting' | 'ready' | 'lost' | 'restore_pending'
export type AudioState = 'off' | 'opening' | 'signal' | 'silent' | 'lost'
export type TestPattern = { kind: 'rainbow' } | { kind: 'identify'; lamp_id: Id }
export type SessionMode = { kind: 'trial' } | { kind: 'show' } | { kind: 'test'; pattern: TestPattern }
export type Recovery = { deadline_ms: number }
export type Snapshot = { version: 1; seq: number; t_ms: number; session_id: Id | null;
  state: SessionState; mode: SessionMode | null; target: Target | null;
  input_state: AudioState; output_state: OutputState; recovery: Recovery | null; armed: boolean; blackout: boolean;
  freeze: boolean; hold: Hold | null; master: number; grid: Grid; faults: Fault[];
  area: Area | null; settings_revision: number; restore: Restore | null;
  active_scene_id: Id | null; pending_cue: Cue | null; transition_until_ms: number | null;
  color: ColorChoice; genre_id: Id | null; palette_id: Id | null }
export type Meter = { input_state: AudioState; rms_dbfs: number | null; peak_dbfs: number | null;
  clipping: boolean; energy: Four; audio_drops: number }
export type Telemetry = { version: 1; seq: number; t_ms: number; session_id: Id | null;
  monitor_id: Id | null; meter: Meter; grid: Grid; lamps: LampFrame[];
  frame_drops: number; pacing_skips: number; scheduler_late_ms: number; limited: boolean;
  section: 'unknown' | 'build' | 'drop' | 'break'; section_confidence: number }
export type AnalysisDetail = { version: 1; seq: number; t_ms: number;
  session_id: Id | null; monitor_id: Id | null;
  spectrum: number[]; band_flux: Four; band_threshold: Four; band_flux_max: Four;
  band_flux_mean: Four; band_flux_std: Four; genre_scores: { id: Id; score: number }[] }
export type Monitor = { id: Id; input: Input }
export type SetupStage = 'discovering' | 'waiting_for_button' | 'checking' | 'loading_areas' | 'idle'
export type SetupEvent = { version: 1; seq: number; operation_id: Id; stage: SetupStage; fault: Fault | null }
export type MidiLearnEvent = { version: 1; seq: number; learn_id: Id;
  state: 'waiting' | 'learned' | 'cancelled' | 'expired'; trigger: MidiTrigger | null }
export type Command<A, T> = { args: A; result: Result<T> }
export type None = Record<string, never>
export type Commands = {
  v1_snapshot: Command<None, Snapshot>
  v1_start: Command<{ input: Input; target: Target }, Snapshot>
  v1_stop: Command<None, Snapshot>
  v1_blackout: Command<{ enabled: boolean; session_id: Id | null }, Snapshot>
  v1_live: Command<{ session_id: Id; action: LiveAction }, Snapshot>
  v1_list_inputs: Command<None, Device[]>
  v1_monitor_input: Command<{ input: Input | null }, Monitor | null>
  v1_subscribe_analysis_detail: Command<{ enabled: boolean }, null>
  v1_discover_bridges: Command<{ operation_id: Id }, Discovery[]>
  v1_probe_bridge: Command<{ operation_id: Id; ip: string }, Trust>
  v1_pair_bridge: Command<{ operation_id: Id; probe_id: Id; accepted_sha256: string; replace_bridge_id?: Id }, Bridge>
  v1_confirm_bridge_trust: Command<{ operation_id: Id; bridge_id: Id; probe_id: Id;
    accepted_sha256: string }, Bridge>
  v1_list_saved_bridges: Command<None, BridgeStatus[]>
  v1_check_bridge: Command<{ operation_id: Id; bridge_id: Id }, BridgeStatus>
  v1_forget_bridge: Command<{ bridge_id: Id }, null>
  v1_list_areas: Command<{ operation_id: Id; bridge_id: Id }, Area[]>
  v1_test_pattern: Command<{ target: Target; pattern: TestPattern; duration_ms: number }, Snapshot>
  v1_restore: Command<{ restore_id: Id; action: 'retry' | 'dismiss' }, Snapshot>
  v1_get_settings: Command<None, SettingsState>
  v1_update_settings: Command<{ expected_rev: number; patch: SettingsPatch; persist: boolean }, SettingsState>
  v1_repair_files: Command<{ kind: 'settings' | 'bridges' | 'restore'; confirmed: boolean }, boolean>
  v1_list_scenes: Command<None, Scene[]>
  v1_list_palettes: Command<None, Palette[]>
  v1_scene_previews: Command<{ scene_ids: Id[]; color: ColorChoice }, ScenePreview[]>
  v1_list_midi_inputs: Command<None, MidiDevice[]>
  v1_midi_learn: Command<{ device_id: Id; action: ShortcutAction }, MidiLearn>
  v1_midi_cancel_learn: Command<{ learn_id: Id }, null>
}
export type Events = {
  'huebeat:v1:state': Snapshot
  'huebeat:v1:telemetry': Telemetry
  'huebeat:v1:analysis_detail': AnalysisDetail
  'huebeat:v1:setup': SetupEvent
  'huebeat:v1:midi_learn': MidiLearnEvent
}
