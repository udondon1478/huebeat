"""All times in ms. Grade at 100 ms intervals as in evidence/score.py."""
import numpy as np
from pathlib import Path
from collections import defaultdict

def reference(p,n):
    act=np.fromfile(p.with_suffix('.act'),'<f4').reshape(-1,2,300)
    b=np.zeros(n)
    w=np.zeros(n)
    h=np.hanning(302)[1:-1]**2+1e-4
    for i,(y,_) in enumerate(act):
        j=slice(i*50,i*50+300)
        b[j]+=h*y
        w[j]+=h
    b/=np.maximum(1e-9,w)
    mx=np.lib.stride_tricks.sliding_window_view(np.pad(b,3,constant_values=-99),7).max(1)
    out=[]
    for k in np.where((b==mx)&(b>0))[0]:
        if out and k-out[-1]<2:continue
        delta=0
        if 0<k<n-1:
            a,v,c=b[k-1:k+2]
            if a-2*v+c<0: delta=.5*(a-c)/(a-2*v+c)
        out.append(k+delta)
    return np.array(out)*20

def score(p):
    header,*lines=p.with_suffix('.txt').read_text().splitlines()
    name,start,end,*_=header.split('\t')
    n=p.with_suffix('.mel').stat().st_size//524
    grid=np.loadtxt(p,delimiter=',',ndmin=2)
    neg=name in {'sweep','noise','silence','speech'}
    if lines:
        refs=[(float(a),np.fromstring(b,sep=',')) for a,b in (line.split('\t') for line in lines)]
    elif not neg: refs=[(0,reference(p,n))]
    times=np.arange(0 if neg else max(8300,float(start)),min(n*20,float(end))-(300 if lines else 0),100)
    rows=[]
    for t in times:
        per,a,bar,conf=grid[min(len(grid)-1,max(0,int((t-6250)//1000)))]
        if neg:
            rows.append((conf if t>=6250 else 0,False,False,bar<0))
            continue
        ref=next(v for at,v in reversed(refs) if t>=at)
        z=np.searchsorted(ref,t)
        if z<1 or z>=len(ref):continue
        length=ref[z]-ref[z-1]
        delta=(a+per*np.ceil((t-a)/per)-ref[z]) if per else np.inf
        def phase(q):return abs(delta/q-round(delta/q))*q<70
        ok=abs(per/length-1)<.06 and phase(length)
        octave=min(abs(per/length-2),abs(per/length-.5)*2)<.06 and phase(length/2)
        rows.append((conf,not(ok or octave),octave,bar<0))
    return name,np.array(rows),neg

def table(folder,pattern,count,threshold):
    failed=[]
    groups=defaultdict(list)
    negatives={}
    paths=list(Path(folder).glob(pattern))
    assert len(paths)==count,len(paths)
    for p in paths:
        name,r,neg=score(p)
        if neg:negatives[name]=r
        else:groups[name].append(r)
    if count==420:assert len(groups)==42 and all(len(g)==10 for g in groups.values())
    print(f'\n### {pattern} ({threshold})\n')
    print('|group|n|total s|used s|used %|wrong/used %|wrong/all %|octave %|unknown bar %|')
    print('|---|---:|---:|---:|---:|---:|---:|---:|---:|')
    for name,g in sorted(groups.items())+[('TOTAL',sum(groups.values(),[]))]:
        r=np.concatenate(g)
        u=r[r[:,0]>=threshold]
        if count!=42 and name=='TOTAL':
            limit=.03 if count==420 else .021
            if not len(u) or u[:,1].mean()>limit:failed.append(name)
        elif count==420 and len(u)>=600 and u[:,1].mean()>.10:
            failed.append(name)
        def pct(i):return f'{100*u[:,i].mean():.3f}' if len(u) else '-'
        print(f'|{name}|{len(g)}|{len(r)/10:.1f}|{len(u)/10:.1f}|{100*len(u)/len(r):.2f}|{pct(1)}|{100*u[:,1].sum()/len(r):.3f}|{pct(2)}|{pct(3)}|')
    for name,r in sorted(negatives.items()):print(f'\n{name} {len(r)/10:.1f}s, used {100*(r[:,0]>=threshold).mean():.3f}%')
    for name,r in negatives.items():
        if (r[:,0]>=threshold).mean()>.05:failed.append(name)
    if failed:raise SystemExit(f"Failed {folder}: {failed}")
if __name__=='__main__':
    table('synth','dev*.csv',42,.75)
    table('synth','test*.csv',420,.75)
    table('real','*.csv',17,.75)
