//! Editing adapter to the model's shared identity reservations.
mod remap;
pub(super) use remap::join_clipboard_outline;
pub(super) use remap::reidentify_clipboard;
pub(super) use remap::reidentify_with_allocator;

impl crate::document_core::DocumentCore {
    pub(crate) fn next_instance_id(&self) -> Result<u32, crate::error::HwpError> {
        self.target_ids.allocate(&self.document, false)
    }
}
