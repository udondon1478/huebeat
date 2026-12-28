// Keyboard activation produces a click with detail zero. Keep its focus.
export function releasePointerFocus(e: { detail: number, currentTarget: { blur(): void } }) {
  if (e.detail > 0) e.currentTarget.blur()
}

// Called from the window handler, including during Japanese composition.
export function shortcut(
  e: KeyboardEvent,
  hand: boolean,
): 'black' | 'cue' | 'keep' | 'next' | 'panel' | { adjust: number } | { look: number } | undefined {
  if (
    e.isComposing ||
    e.keyCode === 229 ||
    e.ctrlKey ||
    e.altKey ||
    e.metaKey ||
    e.shiftKey ||
    (e.repeat && !e.code.startsWith('Arrow')) ||
    (e.target instanceof HTMLElement &&
      (e.target.isContentEditable || e.target.closest('input,textarea,select')))
  )
    return
  switch (e.code) {
    case 'KeyT':
      return 'cue'
    case 'KeyB':
      return 'black'
    case 'KeyH':
      return 'keep'
    case 'KeyN':
      return 'next'
    case 'KeyM':
      return 'panel'
    case 'ArrowUp':
      return { adjust: 5 }
    case 'ArrowDown':
      return { adjust: -5 }
    default:
      if (hand && e.code === 'Digit0') return { look: 9 }
      if (hand && /^Digit[1-9]$/.test(e.code)) return { look: Number(e.code[5]) - 1 }
  }
}

export function relative(start: number, y: number, current: number, height: number) {
  return Math.max(0, Math.min(100, Math.round(start + ((y - current) * 100) / height)))
}
