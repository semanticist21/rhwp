# push.sh <메시지 파일>: 바뀐 파일을 커밋하고 wip/nested-cut을 올린다.
bash /private/tmp/claude-502/s/369488527362/scratchpad/nc/own.sh || exit 1
cd /Users/kkomi/.cache/hannote-parity/sync-l566/nested-wt || exit 1
git -c gc.auto=0 -c maintenance.auto=false commit -qa -F "$1" || exit 1
git -c gc.auto=0 -c maintenance.auto=false push -q https://github.com/semanticist21/rhwp.git HEAD:refs/heads/wip/nested-cut 2>&1 | tail -3
git rev-parse HEAD
