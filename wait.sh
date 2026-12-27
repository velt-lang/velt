#!/bin/bash
# wait.sh <label> <seconds>: waits for a new line "review <label> " with a time in front, from now on or already after 00:46Z
s=0; until grep -qE "^[0-9:]+Z review $1 " <(sed -n "$(($(cat /home/user/w/run/mark)+1)),\$p" /home/user/w/run/b10l/steps); do sleep 2; s=$((s+2)); [ $s -ge $2 ] && break; done
date -u +%H:%M:%S; tail -2 /home/user/w/run/b10l/steps | cut -c1-220
