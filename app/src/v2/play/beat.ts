import type { PlayView } from '../Stage'
export function beatText(
  p: Pick<PlayView, 'open' | 'ever' | 'cue' | 'src' | 'period_ms' | 'anchor_ms'>,
  low: boolean,
) {
  if (!p.open)
    return [
      p.ever ? '音が止まったので、消しています' : '小さな灯だけにしています',
      p.ever ? '鳴れば、すぐ点きます' : '曲が鳴れば、すぐ始まります',
    ]
  if (low) return ['おだやか出力　入']
  if (p.cue === 'sound') return ['音に反応しています', '拍の予想は使っていません']
  if (p.src === 'sound')
    return ['音の立ち上がりで光っています', '拍が分かりしだい、先回りに移ります']
  if (p.src !== 'grid' || !p.period_ms || p.anchor_ms === null)
    return ['ゆっくり光らせています', 'はっきりした音が来たら、合わせて光ります']
}
