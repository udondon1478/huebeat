// 後で Rust 本体にかけるための入力と答え。node vectors.cjs 種 出力 秒
const H=require('./proto.js'),D=require('./drive.cjs'),gen=require('./gen.cjs'),fs=require('fs')
const [,,seed,out,secs]=process.argv,g=gen(+seed,+(secs||600)),c=new H.Conductor(g.lamps,g.seed),L=[]
L.push(['L',g.seed,...g.lamps.flatMap(l=>[l.strip?1:0,l.x])].join(','));let i=0,pend=false
for(const r of g.rows){while(i<g.ops.length&&g.ops[i][0]<=r.at_ms){const o=g.ops[i++];D.op(H,c,o);L.push(['O',o[1],o[2]===''?'-':o[2]].join(','))}
 const o=c.step(D.heard(r,false),r.at_ms+50),G=r.grid
 L.push(['F',r.at_ms,r.low,r.mid,r.high,r.loud,+r.signal,...r.hits.flatMap(h=>h?[h.at_ms,h.strength]:['','']),...(G?[G.period_ms,G.anchor_ms,G.downbeat??'',G.confidence]:['','','','']),c.sec.kind,c.look,c.pal.id,+c.flip,+c.returning,+c.pulled,c.duck,c.palT,...o.flat()].join(','))}
fs.writeFileSync(out,L.join('\n')+'\n');console.log(seed,'灯',g.lamps.length,'コマ',g.rows.length,'操作',g.ops.length)
