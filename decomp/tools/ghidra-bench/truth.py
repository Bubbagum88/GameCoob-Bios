import re,sys,bisect
cfg=sys.argv[1]
splits=[];cur=None
for l in open(cfg+'/splits.txt'):
    m=re.match(r'^(\S.*):$',l)
    if m and not l.startswith('Sections'): cur=m.group(1);continue
    m=re.match(r'\s+\.(?:text|init)\s+start:0x(\w+) end:0x(\w+)',l)
    if m and cur: splits.append((int(m.group(1),16),int(m.group(2),16),cur))
splits.sort()
def unit(a):
    for s,e,u in splits:
        if s<=a<e: return u
    return '?'
def cat(u):
    if u.startswith(('dolphin/','Runtime','MSL_C','TRK')): return 'sdk'
    if u.startswith('jaudio/'): return 'jaudio'
    if u.startswith('bs2/') : return 'game'
    return 'other'
for l in open(cfg+'/symbols.txt'):
    m=re.match(r'(\S+) = \.(\w+):0x(\w+); // type:function size:0x(\w+)',l)
    if not m: continue
    n,sec,a,sz=m.groups(); a=int(a,16)
    u=unit(a)
    print(f"{a:08X}\t{int(sz,16)}\t{n}\t{u}\t{cat(u)}")
