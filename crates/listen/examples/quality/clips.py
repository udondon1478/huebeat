"""Local authorized files only, original evidence/cut.sh offsets."""
from pathlib import Path
import subprocess,sys
import numpy as np
source=Path(sys.argv[1])
out=Path("clips")
out.mkdir(exist_ok=True)
for name,offset,pattern in [
 ("jungle1",90,"tkep017*1-blok*"),("jungle2",90,"tkep017*2-blok*"),
 ("house1",60,"rest033*01-kay*"),("house2",60,"rest033*02-kay*"),
 ("dubstep1",60,"Hfr011*Orison*"),("dubstep2",60,"Hfr011*Backlash*"),
 ("electro1",60,"SOSLP008*Fidget*"),("electro2",60,"SOSLP008*Hell*"),
 ("hiphop1",30,"TheAlways*E.v.a*"),("rock1",60,"s27*01We*"),("rock2",60,"s27*02Sy*"),
 ("dnbmix1",300,"rfs005*"),("dnbmix2",1500,"rfs005*")]:
    path,=source.glob(pattern)
    subprocess.run(["ffmpeg","-v","error","-y","-ss",str(offset),"-t","130","-i",path,
                    "-ac","1","-ar","48000","-f","f32le",out/(name+".f32")],check=True)
n=48000*60
np.zeros(n,'f4').tofile(out/"silence.f32")
rng=np.random.default_rng(2026)
(rng.standard_normal(n)*.1).astype('f4').tofile(out/"noise.f32")
t=np.arange(n)/48000
(.15*np.sin(2*np.pi*(180*t+.3*t*t))).astype('f4').tofile(out/"sweep.f32")
