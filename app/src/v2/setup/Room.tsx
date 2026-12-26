import { useEffect, useRef } from 'react'
import type { Lamp, LampFrame } from '../../ipc/types'

const W = 176,
  H = 84
const linear = (v: number) => (v <= 10 ? v / 3294.6 : ((v / 255 + 0.055) / 1.055) ** 2.4)
const srgb = (v: number) => 255 * (v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055)

function spread(x: number, y: number, strip: boolean, aspect: number) {
  const map = new Float32Array(W * H)
  const count = strip ? 15 : 1
  for (let i = 0; i < map.length; i++) {
    const u = (i % W) / W,
      v = Math.floor(i / W) / H
    const wall = v > 0.86 ? 0.86 + (v - 0.86) * 0.4 : v
    const dy = (wall - y) * (wall > y ? 0.62 : 1.25)
    let sum = 0
    for (let j = 0; j < count; j++) {
      const dx = (u - x - (strip ? (j / 14 - 0.5) * 0.4 : 0)) * aspect
      sum += 1 / (1 + (dx * dx + dy * dy) * (strip ? 52 : 34)) ** 1.55
    }
    map[i] = (sum / count) * (strip ? 1.9 : 1.12) * (v > 0.86 ? 0.42 * (1 - (v - 0.86) * 3.4) : 1)
  }
  return map
}

export function Room({ lamps, frames }: { lamps: Lamp[]; frames?: LampFrame[] }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const current = useRef(frames)
  useEffect(() => {
    current.current = frames
  }, [frames])
  useEffect(() => {
    const cv = canvas.current!,
      ctx = cv.getContext('2d')!
    const buffer = document.createElement('canvas')
    buffer.width = W
    buffer.height = H
    const painter = buffer.getContext('2d')!,
      img = painter.createImageData(W, H)
    let animation = 0
    const resize = () => {
      cancelAnimationFrame(animation)
      const w = cv.clientWidth,
        h = cv.clientHeight,
        d = devicePixelRatio
      if (!w || !h) return
      cv.width = w * d
      cv.height = h * d
      const lights = lamps.map((l, i) => {
        const strip = !!l.archetype?.includes('lightstrip')
        const x =
          0.5 +
          (l.bridge_position?.[0] ??
            l.position?.[0] ??
            (lamps.length === 1 ? 0 : (2 * i) / (lamps.length - 1) - 1)) *
            0.46
        const y = strip ? 0.17 : 0.27
        return { x, y, strip, map: spread(x, y, strip, w / h), id: l.id }
      })
      let last: LampFrame[] | null | undefined = null
      const draw = () => {
        animation = requestAnimationFrame(draw)
        if (last === current.current) return
        last = current.current
        const colors = lights.map((l) =>
          (last?.find((f) => f.lamp_id === l.id)?.channels[0]?.rgb ?? [0, 0, 0]).map(linear),
        )
        for (let i = 0; i < W * H; i++) {
          for (let j = 0; j < 3; j++) {
            let v = 0
            for (let k = 0; k < lights.length; k++) v += lights[k].map[i] * colors[k][j]
            v *= 1.15
            img.data[i * 4 + j] = srgb(v / (1 + 0.35 * v)) + ((i * 7919) % 13) / 13 - 0.5
          }
          img.data[i * 4 + 3] = 255
        }
        painter.putImageData(img, 0, 0)
        ctx.setTransform(d, 0, 0, d, 0, 0)
        ctx.imageSmoothingQuality = 'high'
        ctx.drawImage(buffer, 0, 0, w, h)
        ctx.fillStyle = 'rgba(238,237,232,.16)'
        ctx.fillRect(0, h * 0.86, w, 1)
        lights.forEach(({ x, y, strip }, i) => {
          const color = colors[i],
            m = Math.max(...color)
          ctx.beginPath()
          if (strip) ctx.roundRect(x * w - w * 0.2, y * h - 5, w * 0.4, 10, 5)
          else ctx.arc(x * w, y * h, Math.max(11, Math.min(w, h * 2) * 0.017), 0, 7)
          ctx.fillStyle = 'rgb(' + color.map((v) => srgb(Math.min(1, v * 1.5 + m * 0.16))).join(',') + ')'
          ctx.fill()
          ctx.strokeStyle = 'rgba(238,237,232,.4)'
          ctx.lineWidth = 1.2
          ctx.stroke()
        })
      }
      draw()
    }
    const observer = new ResizeObserver(resize)
    observer.observe(cv)
    return () => {
      observer.disconnect()
      cancelAnimationFrame(animation)
    }
  }, [lamps])
  return (
    <div className="place">
      <canvas ref={canvas} />
    </div>
  )
}
