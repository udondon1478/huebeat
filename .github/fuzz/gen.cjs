// 乱数だけで作る入力。曲は使わない
const LOOK=['drift','pass','rest','heart','tide','call','swap','full','rise','wipe'],PAL=['embers','dusk','deepsea','wisteria','moss','ice','garnet','amber','mist','neon','citrus','candle']
const f32=Math.fround
module.exports=function gen(seed,secs=600){let z=seed*7919%2147483647||1;for(let i=0;i<5;i++)z=z*48271%2147483647
 const q=()=>(z=z*48271%2147483647)/2147483647,any=(a,b)=>a+(b-a)*q(),pick=a=>a[Math.floor(q()*a.length)]
 // 灯: 0番はリボンの部屋、リボン無し、2本、1灯、6灯
 const lamps=pick([[{x:0,strip:true},{x:-.8},{x:.2},{x:.8}],[{x:0,strip:true},{x:-.8},{x:.2},{x:.8}],[{x:-.7},{x:.1},{x:.6}],[{x:-.4,strip:true},{x:.5,strip:true},{x:-.9},{x:.9}],[{x:0,strip:true}],[{x:.3}],[{x:0,strip:true},{x:-.9},{x:-.5},{x:-.1},{x:.3},{x:.7}],[]])
 const rows=[],ops=[];let at=0,song=0,P=60000/any(84,174),anchor=any(0,400),down=0,gain=0,hats=q()<.5
 const kinds={G:[-6,-12,-18,14],W:[-10,-17,-23,14],I:[-40,-18,-26,0],B:[-40,-20,-30,0],C:[-34,-12,-18,0],R:[-38,-13,-9,0]}
 let hits=[null,null,null],last=[-1e9,-1e9,-1e9],kind='I',until=0,on=true,conf=.95,quietTo=0,gridOff=0,shift=0
 while(at<secs*1000){
  if(at>=until){const r=q();kind=r<.4?'G':r<.55?'W':r<.7?'C':r<.8?'B':r<.88?'R':r<.95?'I':'G';const short=(kind==='C'||kind==='B')&&q()<.65;until=at+1000*(short?any(.3,2):any(2,30));if(q()<.12)gain=pick([0,0,-3,-8,-14]);if(q()<.06){P=60000/any(84,174);anchor=at}
   if(q()<.1)gridOff=at+any(500,15000);if(q()<.08)quietTo=at+pick([300,900,1800,3000,5000,8000,15000]);conf=pick([.95,.95,.95,.7,.4]);if(q()<.1)hats=!hats}
  const quiet=at<quietTo,[lo,mi,hi,kick]=kinds[kind],x=((at-anchor)%P+P)%P/P,k=Math.floor((at-anchor)/P)
  const l=lo+gain-(x<.25?0:kick*Math.min(1,(x-.25)*4))+q()-.5,m=mi+gain+q()-.5,h=hi+gain+2*q()-1
  const beatAt=anchor+k*P
  if(!quiet){if(kick&&beatAt!==last[0]&&beatAt>=0){last[0]=beatAt;hits[0]={at_ms:beatAt+any(-4,4),strength:any(.6,1)}}
   if(k%2&&kind!=='B'&&beatAt!==last[1]&&beatAt>=0){last[1]=beatAt;hits[1]={at_ms:beatAt,strength:any(.4,1)}}
   const e=anchor+Math.floor((at-anchor)/(P/4))*P/4;if(hats&&e!==last[2]&&e>=0){last[2]=e;hits[2]={at_ms:e,strength:any(.3,.9)}}}
  const heard=quiet?{at_ms:at,low:-100,mid:-100,high:-100,loud:-100,signal:false,hits:[null,null,null],grid:null}
   :{at_ms:at,low:f32(l),mid:f32(m),high:f32(h),loud:f32(10*Math.log10(10**(l/10)+10**(m/10)+10**(h/10))),signal:true,hits:hits.map(v=>v&&{at_ms:v.at_ms,strength:f32(v.strength)}),grid:at<gridOff||conf<.5&&q()<.5?null:{period_ms:P,anchor_ms:beatAt,downbeat:conf>.6?((k%4)+4)%4:null,confidence:f32(conf)}}
  rows.push(heard)
  const r=q();if(r<.0045){const o=pick(['style','style','style','style','look','look','pal','next','keep','auto','bias','cue','low','low'])
   ops.push([at,o,o==='style'?pick(['000','111','111','100','010','001','110','101','011']):o==='look'?pick([...LOOK,'wipe','wipe']):o==='pal'?pick(PAL):o==='keep'?+(q()<.4):o==='bias'?pick([.7,1,1.3]):o==='cue'?pick(['beat','sound']):o==='low'?+(q()<.3):''])
   if(q()<.3)ops.push([at,'style',pick(['000','111','010'])])}
  if(q()<.0002)at+=pick([400,5000,120000,3600000].slice(0,q()<.15?4:2)),anchor=at // スリープと、処理の途切れ
  at+=q()<.01?40:20
  if(at>4e6)break
 }
 return{lamps,rows,ops,seed:Math.floor(q()*2147483000)+1}}
