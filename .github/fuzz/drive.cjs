const NONE={at_ms:-1e9,strength:0}
// アプリの Hand と同じ順で試作へ渡す
exports.op=function(H,c,[,o,v]){const B=id=>H.LOOKS[id].beat
 if(o==='style')c.setStyle({color:v[0]==='1',duck:v[1]==='1',looks:v[2]==='1'})
 else if(o==='look'){c.keep=false;if(!(c.low&&B(v)))c.manual(v)}
 else if(o==='pal'){c.keep=false;c.manualUntil=c.t+120;c.palFrom=c.pal;if(!(c.returning&&c.palT<.5))c.flipFrom=c.flip;c.flip=c.returning=false;c.pal=H.PALETTES.find(p=>p.id===v);c.palT=0;c.palDur=2.5;c.palHist.push(v);c.palAt=c.t}
 else if(o==='next')c.next();else if(o==='keep')c.keep=!!v
 else if(o==='auto'){c.keep=false;c.manualUntil=-1;c.bias=1}
 else if(o==='bias')c.bias=v;else if(o==='cue')c.setCue(v);else if(o==='low')c.setLow(!!v)}
exports.heard=(r,low)=>({...r,hits:r.hits.map(h=>h??NONE),grid:low?null:r.grid})
