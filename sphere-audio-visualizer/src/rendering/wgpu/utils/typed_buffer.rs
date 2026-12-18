use std::{alloc::Layout, borrow::Borrow, num::NonZeroU64, ops::Deref};

use ptr_meta::Pointee;
use thiserror::Error;
use wgpu::{
    util::{BufferInitDescriptor, DeviceExt},
    BindGroupEntry, BindingResource, Buffer, BufferAsyncError, BufferBinding, BufferDescriptor,
    BufferSlice, BufferUsages, BufferView, CommandEncoder, Device, MapMode, Queue, WasmNotSend,
};

/// A type whose memory layout can be computed from its pointer metadata alone.
///
/// Stable Rust has no `size_of_val_raw`, so this provides it for the types
/// that are stored in [`TypedBuffer`]s: sized types and slices.
pub trait MetadataLayout: Pointee {
    /// Returns the layout of a value of this type with the provided metadata
    fn layout_of_metadata(metadata: Self::Metadata) -> Layout;
}

impl<T> MetadataLayout for T {
    fn layout_of_metadata((): ()) -> Layout {
        Layout::new::<T>()
    }
}

impl<T> MetadataLayout for [T] {
    fn layout_of_metadata(len: usize) -> Layout {
        Layout::array::<T>(len).expect("slice layout overflows isize")
    }
}

/// Returns the size of a value of type T with the provided metadata
pub fn size_of_metadata<T: MetadataLayout + ?Sized>(metadata: T::Metadata) -> usize {
    T::layout_of_metadata(metadata).size()
}

/// Returns the align of a value of type T with the provided metadata
pub fn align_of_metadata<T: MetadataLayout + ?Sized>(metadata: T::Metadata) -> usize {
    T::layout_of_metadata(metadata).align()
}

/// Returns the in-memory representation of `value`
fn bytes_of<T: ?Sized>(value: &T) -> &[u8] {
    // Safety: the bytes of a live reference are readable for its whole size.
    unsafe {
        std::slice::from_raw_parts(value as *const T as *const u8, std::mem::size_of_val(value))
    }
}

/// A wrapper for WGPU buffer containing a Value. The size of the value might
/// not be known at compile time!
pub struct TypedBuffer<B: Borrow<Buffer>, T: MetadataLayout + ?Sized> {
    buffer: B,
    offset: usize,
    metadata: T::Metadata,
}

impl<B: Borrow<Buffer>, T: MetadataLayout + ?Sized> TypedBuffer<B, T> {
    /// Crates a new instance from a WGPU Buffer with offset and metadata
    ///
    /// # Safety
    /// It should be garanteed by the caller that the passed offset and
    /// metadata are valid.
    pub unsafe fn from_buffer(buffer: B, offset: usize, metadata: T::Metadata) -> Self {
        Self {
            buffer,
            offset,
            metadata,
        }
    }

    /// The size of the data inside the [`TypedBuffer`] in bytes
    pub fn size(&self) -> usize {
        size_of_metadata::<T>(self.metadata)
    }

    /// Tries to creates a [`BufferBinding`] for the data inside the
    /// [`TypedBuffer`]. Returns [`None`] if the data has a size of zero.
    pub fn buffer_binding(&self) -> Option<BufferBinding<'_>> {
        Some(BufferBinding {
            buffer: self.buffer.borrow(),
            offset: self.offset as u64,
            size: Some(NonZeroU64::new(self.size() as u64)?),
        })
    }

    /// Tries to creates a [`BindingResource`] for the data inside the
    /// [`TypedBuffer`]. Returns [`None`] if the data has a size of zero.
    pub fn binding(&self) -> Option<BindingResource<'_>> {
        Some(BindingResource::Buffer(self.buffer_binding()?))
    }

    /// Tries to creates a [`BindGroupEntry`] for the data inside the
    /// [`TypedBuffer`]. Returns [`None`] if the data has a size of zero.
    pub fn bind_group_entry(&self, binding: u32) -> Option<BindGroupEntry<'_>> {
        Some(BindGroupEntry {
            binding,
            resource: self.binding()?,
        })
    }

    /// Creates a view of the data in the buffer matching the reference
    /// returned by the passed function.
    ///
    /// The reference passed to the function does not point to valid memory:
    /// the function must only project it to a part of the value (a field or
    /// an element) and must never read through it.
    pub fn view<U: MetadataLayout + ?Sized, F: FnOnce(&T) -> &U>(
        &self,
        mapper: F,
    ) -> TypedBuffer<&Buffer, U> {
        let base = align_of_metadata::<T>(self.metadata);
        let mapped =
            mapper(unsafe { &*ptr_meta::from_raw_parts::<T>(base as *const (), self.metadata) })
                as *const U;

        let (address, metadata) = ptr_meta::to_raw_parts(mapped);

        TypedBuffer {
            buffer: self.buffer.borrow(),
            offset: self.offset + (address as usize - base),
            metadata,
        }
    }

    /// The offset of the [`TypedBuffer`] related to the underlying WGPU
    /// [`Buffer`]
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// The metadata of the data inside the Buffer.
    pub fn metadata(&self) -> T::Metadata {
        self.metadata
    }

    /// Creates a slice of the data in the buffer ready for mapping into main
    /// memory
    pub fn slice(&self) -> TypedBufferSlice<'_, T> {
        let start = self.offset as u64;
        let end = start + self.size() as u64;
        TypedBufferSlice(self.buffer.borrow().slice(start..end), self.metadata)
    }

    /// Unmaps the underlying Buffer
    pub fn unmap(&self) {
        self.buffer.borrow().unmap()
    }

    /// Destroys the underlying buffer
    pub fn destroy(&self) {
        self.buffer.borrow().destroy()
    }
}

impl<B: Borrow<Buffer>, T: MetadataLayout + ?Sized> Deref for TypedBuffer<B, T> {
    type Target = Buffer;

    fn deref(&self) -> &Self::Target {
        self.buffer.borrow()
    }
}

/// The Typed version of the WGPU [`BufferSlice`]
pub struct TypedBufferSlice<'a, T: MetadataLayout + ?Sized>(BufferSlice<'a>, T::Metadata);

impl<'a, T: MetadataLayout + ?Sized> TypedBufferSlice<'a, T> {
    /// Map the buffer. Buffer is ready to map once the callback is called.
    ///
    /// For the callback to complete, either `queue.submit(..)`, `instance.poll_all(..)`, or `device.poll(..)`
    /// must be called elsewhere in the runtime, possibly integrated into an event loop or run on a separate thread.
    ///
    /// The callback will be called on the thread that first calls the above functions after the gpu work
    /// has completed. There are no restrictions on the code you can run in the callback, however on native the
    /// call to the function will not complete until the callback returns, so prefer keeping callbacks short
    /// and used to set flags, send messages, etc.
    pub fn map_async(
        &self,
        mode: MapMode,
        callback: impl FnOnce(Result<(), BufferAsyncError>) + WasmNotSend + 'static,
    ) {
        self.0.map_async(mode, callback)
    }

    /// Synchronously and immediately map a buffer for reading. If the buffer is not immediately mappable
    /// through [`BufferDescriptor::mapped_at_creation`] or [`BufferSlice::map_async`], will panic.
    pub fn as_mapped_range(&self) -> TypedBufferRef<T> {
        TypedBufferRef(self.0.get_mapped_range().unwrap(), self.1)
    }

    /// Gets the metadata of the underlying data
    pub fn metadata(&self) -> T::Metadata {
        self.1
    }
}

/// Typed version of WGPU [`BufferView`]
pub struct TypedBufferRef<T: MetadataLayout + ?Sized>(BufferView, T::Metadata);

impl<T: MetadataLayout + ?Sized> Deref for TypedBufferRef<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        unsafe { &*ptr_meta::from_raw_parts(self.0.as_ptr() as *const (), self.1) }
    }
}

/// Typed version of WGPU [`BufferDescriptor`]
pub struct TypedBufferDescriptor<'a, T: MetadataLayout + ?Sized> {
    /// Debug label of a buffer. This will show up in graphics debuggers for easy identification.
    pub label: Option<&'a str>,
    /// Usages of a buffer. If the buffer is used in any way that isn't specified here, the operation
    /// will panic.
    pub usage: BufferUsages,
    /// Allows a buffer to be mapped immediately after they are made. It does not have to be [`BufferUsages::MAP_READ`] or
    /// [`BufferUsages::MAP_WRITE`], all buffers are allowed to be mapped at creation.
    pub mapped_at_creation: bool,
    /// The metadata of the stored data.
    pub metadata: T::Metadata,
}

/// Typed version of WGPU [`BufferInitDescriptor`]
pub struct TypedBufferInitDescriptor<'a, T: ?Sized> {
    /// Debug label of a buffer. This will show up in graphics debuggers for easy identification.
    pub label: Option<&'a str>,
    /// Usages of a buffer. If the buffer is used in any way that isn't specified here, the operation
    /// will panic.
    pub usage: BufferUsages,
    /// Contents of a buffer on creation, laid out like the shader expects it.
    pub value: &'a T,
}

/// Extension trait for WGPU [`Device`] to create [`TypedBuffer`]
pub trait TypedBufferDeviceExt {
    /// Creates a [`TypedBuffer`] without initial data
    fn create_typed_buffer<T: MetadataLayout + ?Sized>(
        &self,
        descriptor: &TypedBufferDescriptor<T>,
    ) -> TypedBuffer<Buffer, T>;

    /// Creates a [`TypedBuffer`] with initial data
    fn create_typed_buffer_init<T: MetadataLayout + ?Sized>(
        &self,
        descriptor: &TypedBufferInitDescriptor<T>,
    ) -> TypedBuffer<Buffer, T>;
}

impl TypedBufferDeviceExt for Device {
    fn create_typed_buffer<T: MetadataLayout + ?Sized>(
        &self,
        descriptor: &TypedBufferDescriptor<T>,
    ) -> TypedBuffer<Buffer, T> {
        let buffer = self.create_buffer(&BufferDescriptor {
            label: descriptor.label,
            size: size_of_metadata::<T>(descriptor.metadata) as u64,
            usage: descriptor.usage,
            mapped_at_creation: descriptor.mapped_at_creation,
        });
        // Safety: the buffer was created with exactly the size of the data.
        unsafe { TypedBuffer::from_buffer(buffer, 0, descriptor.metadata) }
    }

    fn create_typed_buffer_init<T: MetadataLayout + ?Sized>(
        &self,
        descriptor: &TypedBufferInitDescriptor<T>,
    ) -> TypedBuffer<Buffer, T> {
        let buffer = self.create_buffer_init(&BufferInitDescriptor {
            label: descriptor.label,
            contents: bytes_of(descriptor.value),
            usage: descriptor.usage,
        });
        // Safety: the buffer was initialized with the bytes of the value.
        unsafe { TypedBuffer::from_buffer(buffer, 0, ptr_meta::metadata(descriptor.value)) }
    }
}

/// Represents the errors which could happen when copying from one
/// [`TypedBuffer`] to another.
#[derive(Error, Debug)]
pub enum CopyTypedBufferError {
    /// This error happens when the size of the two passed buffers is not equal.
    #[error("size of the two passed buffer must be equal")]
    SizeNotEqual,
}

/// Extension trait for the WGPU [`CommandEncoder`] to enqueue copy commands
/// for the [`TypedBuffer`]
pub trait TypedBufferCommandEncoderExt {
    /// enqueues a copy command to copy the data from one [`TypedBuffer`] to
    /// another.
    fn copy_typed_buffer<T: MetadataLayout + ?Sized, S: Borrow<Buffer>, D: Borrow<Buffer>>(
        &mut self,
        src: &TypedBuffer<S, T>,
        dst: &TypedBuffer<D, T>,
    ) -> Result<(), CopyTypedBufferError>;
}

impl TypedBufferCommandEncoderExt for CommandEncoder {
    fn copy_typed_buffer<T: MetadataLayout + ?Sized, S: Borrow<Buffer>, D: Borrow<Buffer>>(
        &mut self,
        src: &TypedBuffer<S, T>,
        dst: &TypedBuffer<D, T>,
    ) -> Result<(), CopyTypedBufferError> {
        if src.size() != dst.size() {
            return Err(CopyTypedBufferError::SizeNotEqual);
        }

        self.copy_buffer_to_buffer(
            src,
            src.offset() as u64,
            dst,
            dst.offset() as u64,
            src.size() as u64,
        );

        Ok(())
    }
}

///Extension trait for the WGPU [`Queue`] to write data to a [`TypedBuffer`]
pub trait TypedBufferQueueExt {
    /// Writes data to a [`TypedBuffer`]
    fn write_typed_buffer<T: MetadataLayout + ?Sized, B: Borrow<Buffer>>(
        &self,
        dst: &TypedBuffer<B, T>,
        value: &T,
    );
}

impl TypedBufferQueueExt for Queue {
    fn write_typed_buffer<T: MetadataLayout + ?Sized, B: Borrow<Buffer>>(
        &self,
        dst: &TypedBuffer<B, T>,
        value: &T,
    ) {
        self.write_buffer(dst, dst.offset() as u64, bytes_of(value))
    }
}

/// Extension tarit for the WGPU [`Buffer`] to create [`BindGroupEntry`] for one
/// specified binding.
pub trait BufferExt {
    /// Creates a BindGroupEntry [`BindGroupEntry`] for one specified binding.
    fn as_entire_bind_group_entry(&self, binding: u32) -> BindGroupEntry<'_>;
}

impl BufferExt for Buffer {
    fn as_entire_bind_group_entry(&self, binding: u32) -> BindGroupEntry<'_> {
        BindGroupEntry {
            binding,
            resource: self.as_entire_binding(),
        }
    }
}
