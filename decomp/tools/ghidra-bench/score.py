import sys,re,collections
truth={}
for l in open(sys.argv[1]):
    a,sz,n,u,c=l.rstrip('\n').split('\t'); truth[int(a,16)]=(n,c)
def norm(n):
    n=n.split('::')[-1] if '::' in n and not n.startswith('__') else n
    n=re.sub(r'\(.*','',n)
    return n
def base_mangled(n):  # CW mangled foo__FPv -> foo; Class::foo
    m=re.match(r'^(.+?)__(?:[A-Z0-9]|F)',n);return m.group(1) if m and not n.startswith('__') else n
for path in sys.argv[2:]:
    F={};C=set();V=set()
    for l in open(path):
        p=l.rstrip('\n').split('\t')
        if p[0]=='F': F[int(p[1],16)]=p
        elif p[0]=='C': C.add(p[1])
        elif p[0]=='V': V.add(p[1])
    st=collections.Counter()
    for a,p in F.items():
        named = p[4] not in ('DEFAULT',) and not re.search(r'(^|::)(FUN|thunk_FUN)_',p[3])
        st['funcs']+=1; st['named']+=named
        st['sig']+= p[5]!='DEFAULT'
        if a in truth:
            tn,c=truth[a]; st['start_ok']+=1; st['start_ok_'+c]+=1
            if named:
                st['named_'+c]+=1
                gn=p[3].split('::')[-1]
                ok = gn==tn or gn==base_mangled(tn) or norm(gn)==base_mangled(tn) or tn.endswith(gn)
                st['name_ok' if ok else 'name_wrong']+=1
                if ok: st['name_ok_'+c]+=1
                elif 'wrong' not in st or st['wrongshow']<5: st['wrongshow']+=1; print('  wrong?',hex(a),gn,'truth',tn,file=sys.stderr)
        elif named: st['named_not_truth_start']+=1
    tc=collections.Counter(c for n,c in truth.values())
    print(f"== {path}")
    print(f"functions found {st['funcs']}  starts matching truth {st['start_ok']}/{len(truth)} (sdk {st['start_ok_sdk']}/{tc['sdk']}, jaudio {st['start_ok_jaudio']}/{tc['jaudio']}, game {st['start_ok_game']}/{tc['game']})")
    print(f"named (non-default) {st['named']}  of which at truth starts: correct {st['name_ok']}, wrong {st['name_wrong']}; named elsewhere {st['named_not_truth_start']}")
    print(f"  correct by cat: sdk {st['name_ok_sdk']} jaudio {st['name_ok_jaudio']} game {st['name_ok_game']}")
    print(f"signatures non-default {st['sig']}   classes {len(C)}  vtable syms {len(V)}")
