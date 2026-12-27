#!/bin/bash
cd /home/user/w; for i in $(seq 1 3000); do grep -q "review release ngr" run/b10l/steps && grep -q "review precheck rf4" run/b10l/steps && break; sleep 2; done
VELT_GOLDEN=std/error_cause ./ct.sh wh targets rf5g test --workspace --test golden
