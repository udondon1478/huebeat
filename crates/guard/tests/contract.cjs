// Output every unrounded step: the 100 ms snapshots omit four out of five frames.
const fs = require('node:fs')
const path = require('node:path')
const dir = path.join(__dirname, '../../../design/v2')
const { Conductor } = require(path.join(dir, 'prototype/conductor.js'))
const { Guard, Desk } = require(path.join(dir, 'prototype/guard.js'))
const rows = file => fs.readFileSync(path.join(dir, 'contract', file), 'utf8')
  .trim().split(/\r?\n/).slice(1).map(line => line.split(','))
const grids = rows('grids.csv'), ops = rows('ops.csv')
const c = new Conductor([{x:0, strip:true}, {x:-.8}, {x:.2}, {x:.8}], 7)
const bits = process.argv[2]
if (bits) c.setStyle({color: bits[0] === '1', duck: [false, 'bulb', 'ribbon', 'both'][bits[1]], looks: bits[2] === '1'})
const d = new Desk(.5), g = new Guard(4)
d.strobe_allowed = true
const changes=rows('hits.csv'), hits=Array.from({length:3},()=>({at_ms:-1e9,strength:0}))
let grid = null
for (const [at, low, mid, high, loud, signal] of rows('heard.csv')) {
  const t = +at
  while (grids.length && +grids[0][0] <= t) {
    const [,period,anchor,down,conf] = grids.shift()
    grid = period ? {period_ms:+period, anchor_ms:+anchor, downbeat:down ? +down : null, confidence:+conf} : null
  }
  while(changes.length && +changes[0][0]<=t){const [,band,time,value]=changes.shift(); hits[+band]={at_ms:+time,strength:+value}}
  while (ops.length && +ops[0][0] <= t) {
    const [,op,v] = ops.shift()
    switch (op) {
      case 'cue': c.setCue(v); break
      case 'low': c.setLow(!!+v); d.low_stimulation=!!+v; break
      case 'next': c.next(); break
      case 'keep': c.keep = !!+v; break
      case 'look': c.manual(v); break
      case 'bias': c.bias = +v; break
      case 'blackout': d.black(t); break
      case 'strobe': d.strobe_held = !!+v; break
      case 'master': d.master = +v; break
      default: throw Error(op)
    }
  }
  const w = c.step({at_ms:t, low:+low, mid:+mid, high:+high, loud:+loud, signal:!!+signal, grid,hits}, t+50)
  const q = g.shape(t,w,d.policy())
  g.sent(t)
  console.log([t,d.cap,d.master,+d.blackout,+d.strobe_held,+q.held,+q.strobe,...w.flat(),...q.out.flat(),+d.low_stimulation].join(','))
}