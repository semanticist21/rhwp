한컴 12.30 Mac(2026-12-01)에서 쪽 > 글자 방향 설정으로 바꿔 저장한 세 문단 문서.

- `lie.hwpx`·`lie.hwp`: 영문 눕힘, 머리말/꼬리말 세로 끔. HWPX `textDirection="VERTICAL"`, HWP 구역 정의 추가 바이트 8 = 0x02. 열 길이(`horzsize`) 58672.
- `upright.hwpx`: 영문 세움, 머리말/꼬리말 세로 끔. `VERTICALALL`, `textVerticalWidthHead="0"`, 열 길이 58672.
- `upright_header.hwpx`·`upright_header.hwp`: 영문 세움, 머리말/꼬리말 세로 켬. `textVerticalWidthHead="1"`, HWP 바이트 8 = 0x14, 열 길이 67176.
