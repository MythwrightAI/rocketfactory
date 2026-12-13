#!/bin/sh
# Says one measured run to the factory as `rocketfactory.trial.ran`, which the rocketfactory project's Trials
# pipeline turns into a row of its table. The key is read from its file by mw, never given here.
#   emit.sh '<json>'      the row's fields: title, language, kernel, target, threads, median_ms, peak_mb, build_s,
#                         size_kb, correct, faults, commit, notes
key=$HOME/.config/rocketfactory/trials.key
if [ ! -f "$key" ]; then echo "emit: no key at ~/.config/rocketfactory/trials.key yet; skipped"; exit 0; fi
MW_TOKEN_FILE=$key mw emit rocketfactory.trial.ran --from rocketfactory-trials --data "$1"
