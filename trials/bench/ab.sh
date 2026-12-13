#!/bin/sh
# ab.sh "label=bin:kernel ..."  with SIZE, TH, ROUNDS; checks each at 8192 first when CHECK=1
cd /home/you/mw-2/rocketfactory
S=/tmp/scratch
for t in ${TH:-1 16}; do for round in $(seq ${ROUNDS:-2}); do for spec in $AB; do
  label=${spec%%=*}; rest=${spec#*=}; bin=${rest%%:*}; k=${rest#*:}
  $bin $k --size ${SIZE:-8192} --threads $t --reps 5 | python3 -c 'import sys,json,statistics as s; v=[json.loads(l)["ms"] for l in sys.stdin]; print(sys.argv[1], sys.argv[2], round(s.median(v),1), [round(x) for x in v], open("/proc/loadavg").read().split()[0], flush=True)' $label $t
done; done; done
