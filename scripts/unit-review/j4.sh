# the join's round: j4.sh, results in w/j4/*.txt and a line each in w/j4.log
cd $RV/src4; mkdir -p ../w/j4; L=$RV/w/j4.log; echo "== $(git rev-parse HEAD) $(date -u +%T)" >> $L
t() { n=$1; shift; timeout 5400 bash ../w/s4.sh test --no-fail-fast "$@" > ../w/j4/$n.txt 2>&1; echo "$n exit $? $(date -u +%T) ok $(grep -c '^test result: ok' ../w/j4/$n.txt) failed: $(grep -E '^test .* FAILED$' ../w/j4/$n.txt | cut -d' ' -f2 | tr '\n' ' ') $(grep -oE 'golden: [0-9]+ files.*known' ../w/j4/$n.txt)" >> $L; }
v="$(for x in units_overrides units_keeps units_net units_setting units_disk units_unlisted units_background units_packages units_packages_more units_packages_noted units_packages_turns units_packages_lists install_units std_known check_again behind_any last_counted object_views units_view_identity; do echo --test $x; done)"
t veltc -p veltc $v
t vir -p velt_vir --lib counted
t sema -p velt_sema --lib units --test lang_early_view_rounds --test lang_any_list_views --test lang_generic_cast_views --test lang_viewless_callbacks
for r in 1 2; do export VELT_VIEWS_ROUND=$r; t views$r -p velt_sema --test lang_early_view_rounds --test lang_any_list_views --test lang_generic_cast_views; t objviews$r -p veltc --test object_views; done; unset VELT_VIEWS_ROUND
export VELT_DEBUG_ALLOC=1 VELT_GOLDEN=cycle,capture,closure
t gold --workspace --test golden -- --nocapture
printf 'console.log(1);\n' > ../w/j4/h.velt; VELT_UNITS=2 VELT_UNITS_MAKE=1 VELT_UNITS_DISK=$RV/w/j4/units ../target/debug/velt check ../w/j4/h.velt >> $L 2>&1
VELT_UNITS=always VELT_UNITS_DISK=$RV/w/j4/units t goldunit --workspace --test golden -- --nocapture
echo "== end $(date -u +%T)" >> $L
