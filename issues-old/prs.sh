#!/bin/bash
# prs.sh <worktree> <branch> <msgfile>: one commit on main's head with the message, pushed
set -e; cd /home/user/w/$1; B=$(git merge-base HEAD origin/main); [ "$1" = tuple ] && B=kept-constructor-args
git reset -q --soft $B; git add -A; git -c user.name='Andreas Ekdahl' -c user.email=1434571+andtii@users.noreply.github.com commit -q -F $3; git log -1 --format='%h %s' ; git diff --stat HEAD~1 | tail -1
