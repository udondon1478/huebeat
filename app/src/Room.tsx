import type { CSSProperties, PointerEvent } from 'react'
import type { Lamp, LampFrame, Position } from './ipc/types'
import { clamp, lampColor } from './show'

export function lampPosition(lamp: Lamp): Position | null {
  return lamp.position ?? lamp.bridge_position
}

export function Room({ lamps, frames, selected, onSelect, onMove, children, interrupted }: {
  lamps: Lamp[]; frames: LampFrame[]; selected?: string; onSelect?: (lamp: Lamp) => void
  onMove?: (lamp: Lamp, position: Position) => void; children?: React.ReactNode; interrupted?: boolean
}) {
  function drag(event: PointerEvent<HTMLButtonElement>, lamp: Lamp) {
    if (!event.currentTarget.hasPointerCapture(event.pointerId) || !onMove || event.buttons !== 1) return
    const bounds = event.currentTarget.parentElement!.getBoundingClientRect()
    const x = clamp((event.clientX - bounds.left) / bounds.width, 0.06, 0.94)
    const z = clamp((event.clientY - bounds.top) / bounds.height, 0.14, 0.89)
    onMove(lamp, [(x - 0.06) / 0.44 - 1, lampPosition(lamp)?.[1] ?? 0, (0.89 - z) / 0.75 * 2 - 1])
  }

  return <section aria-label="部屋の正面図" className={'room' + (interrupted ? ' interrupted' : '')}>
    {children}
    <div className="room-lamps">
    {lamps.map(lamp => {
      const position = lampPosition(lamp)
      if (!position) return null
      const [x, , z] = position
      const color = lampColor(frames.find(frame => frame.lamp_id === lamp.id))
      const style = {
        left: (50 + clamp(x, -1, 1) * 44) + '%',
        top: (51.5 - clamp(z, -1, 1) * 37.5) + '%',
        '--light': color,
      } as CSSProperties
      const shape = /(?:^|_)lightstrip(?:_|$)/i.test(lamp.archetype ?? '') ? 'strip' : 'round'
      const className = 'lamp ' + shape + (color ? ' luminous' : '')
      return onSelect
        ? <button key={lamp.id} data-lamp-id={lamp.id} style={style} className={className} aria-pressed={selected === lamp.id}
            onClick={() => onSelect(lamp)}
            onPointerDown={event => { if (event.button === 0) event.currentTarget.setPointerCapture(event.pointerId) }}
            onPointerMove={event => drag(event, lamp)}><span>{lamp.name}</span></button>
        : <span key={lamp.id} data-lamp-id={lamp.id} style={style} className={className} aria-hidden="true"/>
    })}
    </div>
  </section>
}
