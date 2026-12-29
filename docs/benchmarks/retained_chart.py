#!/usr/bin/env python3
import argparse,json,math
from pathlib import Path
from PIL import Image,ImageDraw,ImageFont
BG='#101619';PANEL='#182126';FG='#f0f4f2';MUTED='#aab9b8';SAGE='#9acfae';OLD='#6a7f8e';GRID='#28383e'

def paint(data,fontfile,vertical,gpu=False):
 W,H=(1080,1920) if vertical else (1920,1080)
 im=Image.new('RGB',(W,H),BG);d=ImageDraw.Draw(im)
 def font(n,w=400):
  f=ImageFont.truetype(str(fontfile),n)
  try:f.set_variation_by_axes([w])
  except Exception:pass
  return f
 def t(x,y,s,n,color=FG,w=400,anchor='lt'):d.text((x,y),s,font=font(n,w),fill=color,anchor=anchor)
 M=60 if vertical else 90
 t(M,64,'PENTAD / ENGINEERING',28,SAGE,600);t(W-M,64,'SOFTWARE GPU QUALIFICATION' if gpu else 'CPU DAMAGE PROFILER',24,MUTED,500,'rt')
 t(M,126,'CPU vs software wgpu' if gpu else 'Less repeated rendering',62 if vertical else 72,FG,650)
 t(M,214,'Full offscreen readback · 4K source' if gpu else 'Retained-buffer simulation · 4K source',32,MUTED)
 t(M,262,'Mesa llvmpipe CPU adapter, not hardware GPU' if gpu else 'Before / after caching and damage-region changes',29,MUTED)
 scales=['1','1.25','1.5','2']; vals=[]
 if gpu:
  if not data['complete'] or data['wgpu_adapter_class']!='software': raise ValueError('Software GPU matrix required')
  for layers in (0,11):
   vals.append([(float(s),data['summary'][f'{s}x/{layers}/wgpu']['move_to_rgba_p50_ms'],data['summary'][f'{s}x/{layers}/tiny-skia']['move_to_rgba_p50_ms']) for s in scales])
 else:
  scenes=['crop','layered']; summaries=data['scenarios']
  for scene in scenes:
   vals.append([(float(s),summaries[f'{s}x-{scene}']['summary']['old']['p50']['retained_paint'],summaries[f'{s}x-{scene}']['summary']['new']['p50']['retained_paint']) for s in scales])
 step=50 if gpu else 100
 maxv=math.ceil(max(v for row in vals for _,a,b in row for v in (a,b))/step)*step
 cw=W-2*M if vertical else (W-2*M-40)//2;ch=660 if vertical else 485
 for i,row in enumerate(vals):
  x=M if vertical else M+i*(cw+40); y=335+i*(ch+27) if vertical else 335
  d.rounded_rectangle((x,y,x+cw,y+ch),radius=24,fill=PANEL)
  t(x+30,y+30,('PLAIN CROP' if i==0 else 'CROP WITH 11 LAYERS') if gpu else ('CROP RESIZE' if i==0 else 'LOCAL EDIT OVER 11 LAYERS'),25,MUTED,600)
  t(x+30,y+73,'Median full readback (ms)' if gpu else 'Median retained paint (ms)',30,FG,500)
  d.rounded_rectangle((x+30,y+120,x+48,y+138),radius=4,fill=OLD);t(x+58,y+116,'wgpu / llvmpipe' if gpu else 'Previous Rust',25,MUTED,500);d.rounded_rectangle((x+280,y+120,x+298,y+138),radius=4,fill=SAGE);t(x+308,y+116,'tiny-skia' if gpu else 'Optimized Rust',25,MUTED,500)
  bw=cw-250; stepy=112 if vertical else 68; top=y+180
  for n,(s,a,b) in enumerate(row):
   yy=top+n*stepy;t(x+30,yy+9,f'{s:g}×',27,FG,600)
   start=x+122; hbar=19
   for k,(v,col) in enumerate(((a,OLD),(b,SAGE))):
    p=yy+k*(hbar+4);d.rounded_rectangle((start,p,start+bw,p+hbar),radius=7,fill=GRID)
    d.rounded_rectangle((start,p,start+bw*v/maxv,p+hbar),radius=7,fill=col)
    t(x+cw-29,p-1,f'{v:.1f}',23,FG,500,'rt')
  bottom=top+4*stepy
  if vertical:t(x+30,bottom+8,'Same scale across both panels; zero-based bars.',24,MUTED)
  else:t(x+30,y+ch-30,'Same linear zero-based scale',21,MUTED)
 foot=335+2*(ch+27)+12 if vertical else 863
 t(M,foot,'Tiny-skia is faster in all eight software readback cases.' if gpu else '720 optimized retained frames matched the fresh raster exactly.',28,SAGE,600)
 t(M,foot+43,'48 fresh processes · 30 moves each · same proof executable' if gpu else '3 fresh processes/condition · 30 moves · one logical CPU',25,FG,500)
 t(M,foot+82,'Software wgpu results do not predict performance on a physical GPU.' if gpu else 'Simulated retained paint is not physical Wayland presentation or FPS.',23,MUTED)
 t(M,foot+119,'Source: Capture optimized CPU/wgpu software matrix · 8 scenarios' if gpu else 'Source: Capture CPU pipeline raw results · 8 scenarios',21,MUTED)
 return im

def main():
 p=argparse.ArgumentParser();p.add_argument('--json',type=Path,required=True);p.add_argument('--font',type=Path,required=True);p.add_argument('--out',type=Path,required=True);p.add_argument('--gpu',action='store_true');a=p.parse_args();j=json.loads(a.json.read_text());assert a.gpu or len(j['scenarios'])==8;a.out.mkdir(parents=True,exist_ok=True)
 for vert,name in [(False,'retained-render-16x9.png'),(True,'retained-render-9x16.png')]:paint(j,a.font,vert,a.gpu).save(a.out/(name.replace('retained-render','software-gpu') if a.gpu else name),optimize=True)
if __name__=='__main__':main()
