//! 저장 그림 프레임의 물리 크기. 선언 비율과 HWPUNIT을 구분한다.
//!
//! 상대 크기의 선언 값은 기준 영역에 대한 비율이며, 저장 줄과 그림의
//! 현재 크기는 HWPUNIT이다. 저장 흐름을 소비할 때 두 단위를 비교하거나
//! 상대 비율을 길이로 변환하지 않는다.

use crate::model::image::Picture;

pub(crate) fn stored_picture_size_hu(picture: &Picture) -> (i32, i32) {
    let (w, h) = picture.common.stored_dimensions(&picture.shape_attr);
    (w as i32, h as i32)
}
