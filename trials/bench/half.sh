#!/bin/sh
# Runs a command on one half of the machine's lanes (processors 16-31: eight cores with their second threads), inside
# the memory-capped slice every worker shares, holding both of that half's lanes so nothing else is put there while it
# runs. The slice allows 16 processors' worth of time (1600%), so 16 threads is the most a measured run may use.
T=/home/you/mw-2/compare/target
exec flock -x "$T/gate3.lock" flock "$T/lane-c.lock" flock "$T/lane-d.lock" \
  env LANE=cd LANE_CPUS=16-31 LANE_FOUR=16-19 "$T/capped.sh" taskset -c 16-31 "$@"
