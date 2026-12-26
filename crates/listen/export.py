"""Build in a separate staging directory. No runtime network access."""
import hashlib, sys, urllib.request, subprocess, shutil
import torch, numpy as np, onnxruntime as ort
from rotary_embedding_torch import RotaryEmbedding
from pathlib import Path

def verify(path, sha):
    if hashlib.sha256(Path(path).read_bytes()).hexdigest() != sha:
        raise ValueError(f"SHA-256 mismatch: {path}")

rev = "b95c8ab0c58c2d9fcfd40508ae8dffbc05ac4f5c"
if not Path("official").exists():
    subprocess.run(["git", "clone", "https://github.com/CPJKU/beat_this.git", "official"], check=True)
    subprocess.run(["git", "-C", "official", "checkout", "--detach", rev], check=True)
if subprocess.check_output(["git","-C","official","rev-parse","HEAD"]).decode().strip() != rev:
    raise ValueError("wrong Beat This revision")
if subprocess.check_output(["git","-C","official","status","--porcelain"]):
    raise ValueError("dirty Beat This source")
sys.path.insert(0,str(Path("official").resolve()))
from beat_this.model.beat_tracker import BeatThis

if not Path("final0.ckpt").exists():
    urllib.request.urlretrieve("https://cloud.cp.jku.at/public.php/dav/files/7ik4RrBKTS273gp/final0.ckpt","final0.ckpt")
verify("final0.ckpt","8c328b45f59d8dd3dff219253ff6a8d6482be57d0133a29140e2febbf8eb8331")
torch.set_num_threads(2)
state=torch.load("final0.ckpt",map_location="cpu",weights_only=True)["state_dict"]
model=BeatThis().eval()
model.load_state_dict({k.removeprefix("model."):v for k,v in state.items()})
torch.manual_seed(2026)
x=torch.randn(2,300,128)
with torch.no_grad():
    ref=model(x)

# Avoid tracing the rotary cache at a fixed sequence length.
def rotate(self, x):
    angle=torch.arange(x.size(-2),dtype=x.dtype)[:,None]*self.freqs[None,:]
    a,b=x[...,::2],x[...,1::2]
    c,s=angle.cos(),angle.sin()
    return torch.stack((a*c-b*s,a*s+b*c),-1).flatten(-2)
from beat_this.model import beat_tracker
beat_tracker.len = lambda x: x.shape[0] if torch.is_tensor(x) else len(x)
RotaryEmbedding.rotate_queries_or_keys=rotate
names=["mel","beat","downbeat"]
torch.onnx.export(model,x,"final0.onnx",input_names=names[:1],output_names=names[1:],
    dynamic_axes={n:{0:"batch",1:"frames"} for n in names},opset_version=18)
opt=ort.SessionOptions()
opt.intra_op_num_threads=1
session=ort.InferenceSession("final0.onnx",opt,providers=["CPUExecutionProvider"])
for key,y in zip(names[1:],session.run(None,{"mel":x.numpy()})):
    print(key,abs(y-ref[key].numpy()).max())
    np.testing.assert_allclose(y,ref[key].numpy(),atol=.001)
print(hashlib.sha256(Path("final0.onnx").read_bytes()).hexdigest())
dll=Path(ort.__file__).parent/"capi"/"onnxruntime.dll"
verify(dll,"2bc04b05efbff97049132939640963772cc16225ba1c7f1388993487c8775492")
shutil.copy(dll,".")


verify("final0.onnx","76ff087eecc80cd42cbc15f5121f0172be00281552b27469ff9cf1cab92db10e")
subprocess.run([sys.executable,Path(__file__).with_name("check.py")],check=True)
bundle=Path("listen-model")
bundle.mkdir(exist_ok=True)
shutil.copy("final0.onnx",bundle)
shutil.copy(dll,bundle)
shutil.copy(Path(__file__).with_name("LICENSE-Beat-This"),bundle)
shutil.copy(dll.parent.parent/"LICENSE",bundle/"LICENSE-ONNX-Runtime")
shutil.copy(dll.parent.parent/"ThirdPartyNotices.txt",bundle)
