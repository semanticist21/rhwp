# go.sh <SHA> <번호> [게이트 필터]: 빠른 게이트(mini)와 표본 probe(fedora)를 낸다.
N=$1; F=tests/fixtures/nested-rowspan-edit/cell-spacing-150.hwp; G=samples/nested-rowspan-edit/cell-spacing-0.hwp; H=samples/nested-rowspan-edit/cell-spacing-600.hwp
Q=${3:-test(/nested|rowspan|straddle|rowbreak/)}
bash ~/.cache/hannote-parity/ej.sh mini nc-g$2 7000 bash -c "GATE_TESTS='$Q' bash engine-gate.sh $N"
bash ~/.cache/hannote-parity/ej.sh fedora nc-p$2 14000 env OLD=fba3b8d3e314 bash nc-job.sh $N matrix%$F%$G%$H boxes%$F%40%0%none boxes%$F%40%1%live boxes%$F%40%1%hwp boxes%$F%42%1%live boxes%$F%40%4%live boxes%$F%40%4%hwp boxes%$G%40%0%none boxes%$G%40%1%live boxes%$G%40%1%hwp boxes%$G%40%4%live boxes%$G%40%4%hwp boxes%$G%42%1%live sweep
