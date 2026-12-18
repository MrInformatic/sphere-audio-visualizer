use wgpu::{
    util::{BufferInitDescriptor, DeviceExt},
    Buffer, BufferUsages, Device,
};

/// Describes a buffer initialized with the in-memory representation of `value`
pub struct TypedBufferInitDescriptor<'a, T: ?Sized> {
    /// Debug label of a buffer. This will show up in graphics debuggers for easy identification.
    pub label: Option<&'a str>,
    /// Usages of a buffer. If the buffer is used in any way that isn't specified here, the operation
    /// will panic.
    pub usage: BufferUsages,
    /// Contents of a buffer on creation, laid out like the shader expects it.
    pub value: &'a T,
}

/// Extension trait for WGPU [`Device`] to create buffers from typed values
pub trait TypedBufferDeviceExt {
    /// Creates a buffer containing the bytes of `descriptor.value`
    fn create_typed_buffer_init<T: ?Sized>(
        &self,
        descriptor: &TypedBufferInitDescriptor<T>,
    ) -> Buffer;
}

impl TypedBufferDeviceExt for Device {
    fn create_typed_buffer_init<T: ?Sized>(
        &self,
        descriptor: &TypedBufferInitDescriptor<T>,
    ) -> Buffer {
        // Safety: the bytes of a live reference are readable for its whole size.
        let contents = unsafe {
            std::slice::from_raw_parts(
                descriptor.value as *const T as *const u8,
                std::mem::size_of_val(descriptor.value),
            )
        };
        self.create_buffer_init(&BufferInitDescriptor {
            label: descriptor.label,
            contents,
            usage: descriptor.usage,
        })
    }
}
