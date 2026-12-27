import re,subprocess,sys
for t in sys.argv[1:]:
    o=subprocess.run(["callgrind_annotate","--inclusive=yes","--auto=no","--threshold=100",f"/root/cg/{t}/cg.out"],capture_output=True,text=True).stdout
    d={}
    for l in o.split("\n"):
        m=re.match(r"\s*([\d,]+) \([^)]*\)\s+\S+?:(.*?) \[",l)
        if m: d.setdefault(m[2],int(m[1].replace(",",""))/1e6)
    W=["velt_sema::program::build_checked","velt_sema::finalize::build_defs","velt_sema::finalize::mark_absent","velt_sema::readonly::erase","velt_sema::finalize::adt_def","velt_sema::module_state::check_locked_access_of","velt_sema::body::lazy_std::live::units_walk::units_live_set","velt_sema::body::lazy_std::live::roots::seed_units_named","velt_sema::body::lazy_std::live::units_walk::walks","velt_sema::body::lazy_std::units_defs::units_stubs","velt_sema::whole_check::check_timed","velt_sema::units::disk::load"]
    print(t," ".join(f"{w.split('::')[-1]}={d.get(w,0):.1f}" for w in W))
