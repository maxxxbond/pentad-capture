#!/usr/bin/env python3
"""Create accessible zero-based benchmark cards from committed measurement JSON."""
import argparse
import json
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

BG='#101619'; PANEL='#182126'; FG='#f0f4f2'; MUTED='#aab9b8'; SUBTLE='#526265'; SAGE='#9acfae'; AMBER='#e3b478'; QT='#6a7f8e'; TRACK='#28383e'
METRICS=[('STARTUP','Process → first RGBA','process_to_first_frame_ms','ms',1),('MEMORY','Peak process RSS','peak_rss_kib','MiB',1024),('RENDER','Full repaint + readback','drag_to_rgba_ms','ms',1)]


def render(raw, keys, font_path, vertical, source_name):
    W,H=(1080,1920) if vertical else (1920,1080)
    im=Image.new('RGB',(W,H),BG); d=ImageDraw.Draw(im)
    def font(n,w=400):
        f=ImageFont.truetype(str(font_path),n)
        try: f.set_variation_by_axes([w])
        except Exception: pass
        return f
    def txt(x,y,s,n,color=FG,w=400,anchor='lt'):
        d.text((x,y),s,font=font(n,w),fill=color,anchor=anchor)
    margin=60 if vertical else 90
    txt(margin,64,'PENTAD / ENGINEERING',28,SAGE,600)
    txt(W-margin,64,'EXPERIMENTAL BUILD',25,MUTED,500,'rt')
    txt(margin,126,'Capture: Qt vs Rust',64 if vertical else 72,FG,650)
    source_label='4K' if raw['source']==[3840,2160] else '1080p'
    txt(margin,214,f'Controlled {source_label} software-rendering benchmark',33,MUTED,400)
    txt(margin,264,'1080 × 740 viewport • 1× scale • lower is better',29,MUTED,400)
    summaries=raw['summary']; data=[summaries[k] for k in keys]
    if len(keys)!=2: raise ValueError('This card compares exactly two measured versions')
    y0=340 if vertical else 348
    card_w= W-2*margin if vertical else (W-2*margin-40*2)//3
    card_h=430 if vertical else 465
    for i,(tag,title,key,unit,divisor) in enumerate(METRICS):
        x=margin if vertical else margin+i*(card_w+40)
        y=y0+i*(card_h+24) if vertical else y0
        base,new=(row[key]/divisor for row in data)
        if base<=0 or new<=0: raise ValueError('Only positive measured comparable values are allowed')
        improvement=(1-new/base)*100
        label=f'{abs(improvement):.0f}% '+('lower' if improvement>=0 else 'higher')
        color=SAGE if improvement>=0 else AMBER
        d.rounded_rectangle((x,y,x+card_w,y+card_h),radius=24,fill=PANEL)
        txt(x+30,y+30,tag,24,MUTED,600)
        txt(x+30,y+74,title,30,FG,500)
        txt(x+30,y+125,label,64,color,650)
        for j,(name,val,c) in enumerate([('Qt RC1',base,QT),('Rust/iced',new,color)]):
            yy=y+230+j*92
            txt(x+30,yy,name,25,MUTED,500)
            n=f'{val:,.1f}' if val>=100 else f'{val:.2f}'.rstrip('0').rstrip('.')
            txt(x+card_w-30,yy,f'{n} {unit}',30,FG,600,'rt')
            xx=x+30; bw=card_w-60; by=yy+47
            d.rounded_rectangle((xx,by,xx+bw,by+19),radius=9,fill=TRACK)
            d.rounded_rectangle((xx,by,xx+bw*val/max(base,new),by+19),radius=9,fill=c)
    footer=y0+3*(card_h+24)+12 if vertical else 857
    n=min(len(raw['raw'][keys[0]]),len(raw['raw'][keys[1]]))
    txt(margin,footer,f'{n} fresh processes per build • same fixture • rotated order',27,FG,500)
    txt(margin,footer+43,'Offscreen RGBA is not compositor presentation or input-to-photon.',24,MUTED)
    txt(margin,footer+80,f'Source: Capture benchmark {source_name}',21,MUTED)
    return im


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--json',type=Path,required=True);p.add_argument('--font',type=Path,required=True)
    p.add_argument('--baseline',default='qt');p.add_argument('--new',default='iced');p.add_argument('--out',type=Path,required=True)
    a=p.parse_args(); j=json.loads(a.json.read_text())
    if j['mode']!='headless_no_compositor':p.error('Refuse data of different measurement scope')
    if j['viewport']!=[1080,740] or j['source'] not in ([3840,2160],[1920,1080]) or j['scale']!=1:p.error('Refuse incompatible fixture')
    a.out.mkdir(parents=True,exist_ok=True)
    for vert, name in [(False,'capture-benchmark-16x9.png'),(True,'capture-benchmark-9x16.png')]:
        render(j,(a.baseline,a.new),a.font,vert,a.json.name).save(a.out/name,optimize=True)
if __name__=='__main__':main()
