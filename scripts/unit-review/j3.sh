cd $RV/src4; git rev-parse HEAD; date -u +%T
bash ../w/s4.sh build -q --workspace 2>&1 | grep -E '^(error|warning)' -A9 | head -60; mkdir -p ../w/jn3; cp ../target/debug/velt ../target/debug/libvelt_support.a ../w/jn3/; cp -r std ../w/jn3/; date -u +%T
