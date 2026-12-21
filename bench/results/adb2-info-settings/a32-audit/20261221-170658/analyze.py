import json,sys,os,statistics as st
d=sys.argv[1]
runs=['stock-a','native-a','stock-b','native-b','default','stock-c']
med={}
print("| set | workload | n | median ms | mean ms | sd/mean % | mean/median |")
print("|---|---|--:|--:|--:|--:|--:|")
for r in runs:
  for w in ['info','settings_get']:
    p=os.path.join(d,r,w+'.json')
    if not os.path.exists(p): print(f"| {r} | {w} | MISSING |"); continue
    R=json.load(open(p))['results'][0]; t=[x['time_wall_clock']['value']*1000 for x in R['measurements']]; bad=sum(1 for x in R['measurements'] if x.get('exit_code',0)!=0); assert bad==0,(p,bad)
    m=st.median(t); mu=st.mean(t); sd=st.stdev(t)
    med[(r,w)]=m
    print(f"| {r} | {w} | {len(t)} | {m:.1f} | {mu:.1f} | {100*sd/mu:.1f} | {mu/m:.3f} |")
print()
for w in ['info','settings_get']:
  s=[med[(r,w)] for r in runs if r.startswith('stock')]
  print(f"{w}: stock medians {[round(x,1) for x in s]} spread max/min-1 = {100*(max(s)/min(s)-1):.1f}%")
  for r in ['native-a','native-b','default']:
    c=med[(r,w)]; print(f"  {r} {c:.1f} ms: ratio range {min(s)/c:.2f}-{max(s)/c:.2f}x")
  ad=[med[(r,w)] for r in ['native-a','native-b','default']]
  print(f"  worst case min(stock)/max(adb2) = {min(s)/max(ad):.3f}x")
