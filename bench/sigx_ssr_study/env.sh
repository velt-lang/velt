# Settings the scripts share. WORK: where builds, Node 22, outputs and profiles go (default
# ~/sigx-ssr-study). VELT: a release velt (with its runtime beside it); VELT_STD: its std.
ST=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
D=${WORK:-$HOME/sigx-ssr-study}; mkdir -p $D
V=${VELT:-velt}; S=${VELT_STD:-$(dirname "$(command -v $V)")/../../std}
C=$D/cg; mkdir -p $C
export PATH=$D/node22/bin:$PATH
