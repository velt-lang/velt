# mkrepo.sh <ref> <dir>: packages/http-server of the ref as a repository of its own
set -e; export GIT_CONFIG_GLOBAL=/dev/null
mkdir -p $2; git -C /home/user/velt archive $1 packages/http-server | tar -xm --strip-components=2 -C $2
cd $2; git init -q -b main; git add -A; git -c user.name=x -c user.email=x@example.com commit -qm x; git log --oneline | head -1
