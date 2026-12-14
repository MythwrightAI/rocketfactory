#!/bin/sh
# Runs a command on one half of the machine's lanes (processors 16-31: eight cores with their second threads), inside
# the memory-capped slice every worker shares, holding both of that half's lanes so nothing else is put there while it
# runs. The slice allows 16 processors' worth of time (1600%), so 16 threads is the most a measured run may use.
#   RF_CAPPED   the script that runs a command inside that memory cap (`"$RF_CAPPED" <command>`); it must be set
#   RF_LOCKS    the folder of the lanes' lock files (gate3.lock, lane-c.lock, lane-d.lock); RF_CAPPED's by default
: "${RF_CAPPED:?is unset; set it to the script that runs a command inside the memory cap (trials/BRIEF.md)}"
L=${RF_LOCKS:-$(dirname "$RF_CAPPED")}
exec flock -x "$L/gate3.lock" flock "$L/lane-c.lock" flock "$L/lane-d.lock" \
  env LANE=cd LANE_CPUS=16-31 LANE_FOUR=16-19 "$RF_CAPPED" taskset -c 16-31 "$@"
