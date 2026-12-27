import numpy as np, onnxruntime as ort, time
o=ort.SessionOptions()
o.intra_op_num_threads=1
s=ort.InferenceSession('final0.onnx',o,providers=['CPUExecutionProvider'])
x=np.arange(22050*30)/22050
t=x%.5
rng=np.random.default_rng(5)
a=np.sin(2*np.pi*(56*t-1.8*np.exp(-t*70)))*np.exp(-16*t)+rng.normal(size=t.shape)*(.18*np.exp(-65*(t%.25))+.3*np.exp(-30*((x+.5)%1)))
m=np.linspace(.45,15+27*np.log(11)/np.log(6.4),130)
f=np.where(m<15,m*200/3,1000*6.4**((m-15)/27))
v=(np.arange(513)*22050/1024)[:,None]-f
fb=np.maximum(0,np.minimum(v[:,:-2]/np.diff(f)[:-1],-v[:,2:]/np.diff(f)[1:]))
mel=np.log1p(abs(np.fft.rfft(np.lib.stride_tricks.sliding_window_view(np.pad(a,512,mode='reflect'),1024)[::441][:1500]*np.hanning(1025)[:-1]))@fb*1000/32).astype('f4')
for n in [300]*6+[1500]:
    t=time.perf_counter()
    b=s.run(None,{'mel':mel[None,:n]})[0][0]
    peaks=np.where((b>0)&(b>=np.roll(b,1))&(b>=np.roll(b,-1)))[0]
    print(n,time.perf_counter()-t,peaks)
assert all(np.min(abs(peaks-i))<=3 for i in range(0,1500,25))
