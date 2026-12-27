"""Run from staging directory. CUDA is only used for offline evaluation."""
import sys,time
from pathlib import Path
import torch,numpy as np
sys.path.insert(0,str(Path("official").resolve()))
from beat_this.model.beat_tracker import BeatThis
m=BeatThis().eval()
state=torch.load("final0.ckpt",map_location="cpu",weights_only=True)["state_dict"]
m.load_state_dict({k.removeprefix("model."):v for k,v in state.items()})
m.cuda()
torch.backends.cudnn.allow_tf32=False
torch.backends.cuda.matmul.allow_tf32=False

@torch.inference_mode()
def run(p):
    mel=np.fromfile(p,'<f4').reshape(-1,131)[:,:128]
    x=torch.tensor(mel,device='cuda').unfold(0,300,50).transpose(1,2)
    a=[]
    for batch in x.split(16):
        out=m(batch)
        a.append(torch.stack([out['beat'],out['downbeat']],1).cpu().numpy())
    np.concatenate(a).tofile(p.with_suffix('.act'))

d=Path(sys.argv[1])
total=int(sys.argv[2])
t=time.time()
while True:
    for p in sorted(d.glob('*.mel')):
        if not p.with_suffix('.act').exists():
            run(p)
    n=len(list(d.glob('*.act')))
    print(n,round(time.time()-t),flush=True)
    if n>=total: break
    time.sleep(3)
