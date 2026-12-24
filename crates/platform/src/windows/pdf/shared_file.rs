// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The file a PDF is read from, as a stream that leaves it free for others.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use windows::Storage::Streams::IRandomAccessStream;
use windows::Win32::Foundation::{
    E_NOTIMPL, S_FALSE, S_OK, STG_E_ACCESSDENIED, STG_E_INVALIDFUNCTION, STG_E_INVALIDPOINTER,
};
use windows::Win32::System::Com::{
    ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC, STGTY_STREAM,
    STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::System::WinRT::{BSOS_DEFAULT, CreateRandomAccessStreamOverStream};
use windows::core::{HRESULT, Ref, implement};

use crate::error::PlatformError;

/// A file as a stream for the PDF renderer, open the way `std` opens files: others may rename,
/// move, delete and write it meanwhile. The Storage API (`StorageFile`) refuses them that for as
/// long as Windows holds the document, so a file on a slow share, or a drawing that takes long to
/// render, couldn't be renamed while Arke showed it.
#[implement(IStream)]
struct SharedFile(File);

/// The file `path` as a stream that leaves it free (see [`SharedFile`]).
pub(super) fn shared_stream(path: &Path) -> Result<IRandomAccessStream, PlatformError> {
    let stream: IStream = SharedFile(File::open(path)?).into();
    // SAFETY: a stream just made; the reference returned is counted.
    Ok(unsafe { CreateRandomAccessStreamOverStream(&stream, BSOS_DEFAULT) }?)
}

impl ISequentialStream_Impl for SharedFile_Impl {
    fn Read(&self, pv: *mut std::ffi::c_void, cb: u32, pcbread: *mut u32) -> HRESULT {
        if pv.is_null() {
            return STG_E_INVALIDPOINTER;
        }
        // SAFETY: the caller's buffer has room for `cb` bytes; zeroed before it is made a slice,
        // as it may never have been written.
        unsafe { std::ptr::write_bytes(pv.cast::<u8>(), 0, cb as usize) };
        // SAFETY: the same buffer, written just above.
        let mut out = unsafe { std::slice::from_raw_parts_mut(pv.cast::<u8>(), cb as usize) };
        let mut filled = 0;
        let mut result = S_OK;
        while !out.is_empty() {
            match (&self.0).read(out) {
                Ok(0) => {
                    result = S_FALSE;
                    break;
                }
                Ok(n) => {
                    filled += n as u32;
                    out = &mut out[n..];
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => {
                    result = windows::core::Error::from(err).code();
                    break;
                }
            }
        }
        if !pcbread.is_null() {
            // SAFETY: the caller's count, checked above.
            unsafe { *pcbread = filled };
        }
        result
    }

    fn Write(&self, _: *const std::ffi::c_void, _: u32, _: *mut u32) -> HRESULT {
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for SharedFile_Impl {
    fn Seek(&self, offset: i64, origin: STREAM_SEEK, new: *mut u64) -> windows::core::Result<()> {
        let to = match origin {
            // The offset is unsigned from the start (`IStream::Seek`).
            STREAM_SEEK_SET => SeekFrom::Start(offset.cast_unsigned()),
            STREAM_SEEK_CUR => SeekFrom::Current(offset),
            STREAM_SEEK_END => SeekFrom::End(offset),
            _ => return Err(STG_E_INVALIDFUNCTION.into()),
        };
        let at = (&self.0).seek(to)?;
        if !new.is_null() {
            // SAFETY: the caller's out parameter.
            unsafe { *new = at };
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> windows::core::Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }

    fn CopyTo(
        &self,
        _: Ref<IStream>,
        _: u64,
        _: *mut u64,
        _: *mut u64,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Commit(&self, _: &STGC) -> windows::core::Result<()> {
        Ok(())
    }

    fn Revert(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> windows::core::Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> windows::core::Result<()> {
        Err(STG_E_INVALIDFUNCTION.into())
    }

    fn Stat(&self, stat: *mut STATSTG, _: &STATFLAG) -> windows::core::Result<()> {
        if stat.is_null() {
            return Err(STG_E_INVALIDPOINTER.into());
        }
        let size = self.0.metadata()?.len();
        // SAFETY: the caller's STATSTG. No name: a null one is allowed, and nothing here asks.
        unsafe {
            *stat = STATSTG {
                r#type: STGTY_STREAM.0.cast_unsigned(),
                cbSize: size,
                ..Default::default()
            };
        }
        Ok(())
    }

    fn Clone(&self) -> windows::core::Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}
