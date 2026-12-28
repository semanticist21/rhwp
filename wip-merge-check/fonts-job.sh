#!/usr/bin/env bash
# fonts-job.sh: 이 작업기의 글꼴과 svg2pdf/subsetter 원본을 보인다.
fc-list : file family style variable fontformat | sort | awk '{print NR": "$0}' | cut -c1-200
ls ~/.cargo/registry/src/*/ | grep -E "subsetter|svg2pdf" ; ls -d vendor* 2>/dev/null
