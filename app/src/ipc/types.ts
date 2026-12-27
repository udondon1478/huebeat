export type Id = string
export type RGB = [number, number, number]
export type Position = [number, number, number]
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
export type Lamp = { id: Id; name: string; archetype: string | null; channels: number[];
  bridge_position: Position | null; position: Position | null; role: Id | null }
export type Area = { id: Id; name: string; availability: 'available' | 'busy' | 'unknown'; lamps: Lamp[] }
export type Delivery = 'not_sent' | 'simulated' | 'sent_unconfirmed' | 'unknown'
export type LampFrame = { lamp_id: Id; channels: { channel_id: number; rgb: RGB }[];
  delivery: Delivery; last_sent_at_ms: number | null }
export type Fault = { code: 'invalid_argument' | 'busy' | 'stale_session' | 'stale_revision' |
  'input_lost' | 'bridge_unavailable' | 'area_missing' | 'area_busy' | 'authentication' | 'link_button' |
  'trust_required' | 'trust_changed' | 'stream_failed' | 'restore_pending' | 'save_failed' |
  'settings_corrupt' | 'shortcut_conflict' | 'scene_failed' | 'preview_failed' | 'unsupported' |
  'transport'; source: 'input' | 'hue' | 'session' | 'settings' | 'scene' | 'control';
  retryable: boolean; message: string; lamp_ids: Id[] }
export type Restore = { id: Id; target: Extract<Target, { kind: 'hue' }>;
  pending: { lamp_id: Id; name: string; fault: Fault | null }[] }
