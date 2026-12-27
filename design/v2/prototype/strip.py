"""trace.json を色の帯にする: 上=状態, 4行=灯。 strip.py in.json out.png 開始秒 終了秒 行の秒数 幅"""
import json,sys;from PIL import Image,ImageDraw
D=json.load(open(sys.argv[1],encoding='utf8'));T=D['trace'];a,b,row,W=map(float,sys.argv[3:7]);W=int(W);n=int(-(-(b-a)//row));H=74
K={'idle':20,'quiet':50,'break':80,'build':130,'groove':150,'drive':200,'peak':255}
im=Image.new('RGB',(W,n*H),(30,30,30));px=im.load();N=len(T[0][4]);dt=T[1][0]-T[0][0]
g=lambda v:int(255*min(1,max(0,(12.92*v if v<.0031308 else 1.055*v**(1/2.4)-.055))))
for r in range(n):
    for x in range(W):
        i=int((a+(r+x/W)*row-T[0][0])/dt)
        if 0<=i<len(T):
            for y in range(6):px[x,r*H+y]=(K[T[i][1]],)*3
            for l in range(N):
                c=tuple(map(g,T[i][4][l]))
                for y in range(15):px[x,r*H+8+l*16+y]=c
im.save(sys.argv[2])
