# thvir.sh <label> <dir> <file> <n...>: VIR without threads against with, both with cure 1
cd /home/user/b9; l=$1 d=$2 f=$3; shift 3
bash vir2.sh ${KIT:-ti} $d $f $PWD/out/th/$l.0 VELT_TRIAL_CATCH=1
for n in "$@"; do bash vir2.sh ${KIT:-ti} $d $f $PWD/out/th/$l.$n VELT_TRIAL_CATCH=1 VELT_TRIAL_PUT=$n VELT_TRIAL_THREADS=1 VELT_TRIAL_MOVE=1; grep -E "NOT|LOST|not joined|another|panicked|ICE|two copies|not decoded" out/th/$l.$n.err | cut -c1-260; cmp out/th/$l.0 out/th/$l.$n && echo "$l N=$n same bytes ($(stat -c %s out/th/$l.$n))" || python3 virfn.py out/th/$l.0 out/th/$l.$n 1 | cut -c1-600; done
