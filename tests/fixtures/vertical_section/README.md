한컴 12.30 Mac(2026-12-01)에서 쪽 > 글자 방향 설정으로 바꿔 저장한 세 문단 문서.

- `lie.hwpx`·`lie.hwp`: 영문 눕힘, 머리말/꼬리말 세로 끔. HWPX `textDirection="VERTICAL"`, HWP 구역 정의 추가 바이트 8 = 0x02. 열 길이(`horzsize`) 58672.
- `upright.hwpx`: 영문 세움, 머리말/꼬리말 세로 끔. `VERTICALALL`, `textVerticalWidthHead="0"`, 열 길이 58672.
- `upright_header.hwpx`·`upright_header.hwp`: 영문 세움, 머리말/꼬리말 세로 켬. `textVerticalWidthHead="1"`, HWP 바이트 8 = 0x14, 열 길이 67176.
- `objects.hwpx`: 영문 눕힘에 글자처럼 둔 그림(9600×9600)·표(8504×5668)를 제 문단에 넣은 문서. 개체 줄 `vertsize`는 개체 실제 폭 + 좌우 바깥 여백(표 9070), 표는 쪽 왼쪽 94.9–125mm·위 46.4–66.3mm에 선다.
- `objects_wide.hwpx`: 머리말/꼬리말 세로 켬에 폭 148mm 표(`vertsize` 42520)를 둔 문서. 표는 혼자 2쪽에 서고 모두 3쪽이다.
- `captions.hwpx`: `objects.hwpx`에 표 아래 캡션·그림 왼쪽 캡션을 넣어 한컴이 다시 저장한 문서. 캡션은 개체와 함께 가로로 서고, 그림 줄 `vertsize`는 그림 + 캡션 폭 + 간격(18954)이며 표 줄은 9070 그대로다.
