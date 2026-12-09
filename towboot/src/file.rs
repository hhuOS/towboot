//! File handling

use core::cell::RefCell;
use core::ops::Deref;

use alloc::borrow::ToOwned;
use alloc::collections::btree_set::BTreeSet;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::ToString;
use alloc::{vec::Vec, vec};

use log::{debug, info, error};

use uefi::{CStr16, Char16, prelude::*};
use uefi::boot::{find_handles, open_protocol_exclusive};
use uefi::fs::{Path, PathBuf};
use uefi::data_types::CString16;
use uefi::proto::media::fs::SimpleFileSystem;
use uefi::proto::media::file::{
    File as UefiFile, FileAttribute, FileInfo, FileMode, FileType, RegularFile
};

use super::mem::{Allocation, SegmentAllocator};
use towboot_config::Quirk;

/// An opened file.
pub(crate) struct File<'a> {
    name: &'a str,
    file: RegularFile,
    size: usize,
}

impl<'a> File<'a> {
    /// Opens a file.
    ///
    /// The path can be:
    /// * relative to the current working directory
    /// * relative to the volume we were loaded from (if it starts with `\`)
    /// * on a different volume (if it starts with `fs?:`)
    /// 
    /// Relative paths in a configuration file are resolved relative to
    /// `config.src` in the main function.
    /// The current working directory may start with `fsX:\`.
    ///
    /// Possible errors:
    /// * `Status::INVALID_PARAMETER`: the volume identifier is invalid
    /// * `Status::NOT_FOUND`: the file does not exist
    /// * `Status::PROTOCOL_ERROR`: the file name is not a valid string
    /// * `Status::UNSUPPORTED`: the given path does exist, but it's a directory
    pub(crate) fn open(
        name: &'a str, image_fs_handle: Handle, cwd: &Path,
    ) -> Result<Self, Status> {
        info!("loading file '{name}'...");
        let file_name = CString16::try_from(name)
            .map_err(|e| {
                error!("filename is invalid because of {e:?}");
                Status::PROTOCOL_ERROR
            })?;
        // resolve paths relative to the shell's current directory
        // cwd may start with "fsX:"
        let file_path = Path::new(&file_name);
        let file_path_components = file_path.components();
        let root = char_slice_to_string(
            file_path
                .components()
                .next()
                .expect("file name is empty")
        ).to_string();
        let file_name = if file_name.iter().next() != Some(
            &Char16::try_from('\\').unwrap()
        ) && !root.starts_with("fs") && !root.ends_with(':') {
            let mut file_path = PathBuf::new();
            // relative to the root
            file_path.push(cwd);
            for c in file_path_components {
                file_path.push(char_slice_to_string(c).deref());
            }
            file_path.to_cstr16().to_owned()
        } else { file_name };
        let file_path = Path::new(&file_name);
        // resolve absolute paths (fs0:\kernel.elf)
        let mut file_path_components = file_path.components();
        let (
            fs_handle, file_name,
        ) = if let Some(root) = file_path_components.next().map(char_slice_to_string) && root.to_string().ends_with(':') {
            if let Some(idx) = root
                .to_string()
                .to_lowercase()
                .strip_suffix(':')
                .unwrap()
                .strip_prefix("fs") {
                let filesystems = find_handles::<SimpleFileSystem>()
                    .map_err(|e| e.status())?;
                let fs = filesystems.into_iter().nth(
                    idx.parse::<usize>().map_err(|_| {
                        error!("{idx} is not a number");
                        Status::INVALID_PARAMETER
                    })?
                ).ok_or(Status::NOT_FOUND)?;
                let mut file_path = PathBuf::new();
                // relative to the root
                file_path.push(Path::new(&CString16::try_from("").unwrap()));
                for c in file_path_components {
                    file_path.push(CStr16::from_char16_with_nul(c).expect(
                        "path component is not null-terminated"
                    ));
                }
                Ok((fs, file_path.to_cstr16().to_owned()))
            } else {
                error!("don't know how to open {root}");
                Err(Status::INVALID_PARAMETER)
            }?
        } else {
            (image_fs_handle, file_name)
        };
        debug!("resolved file name to {image_fs_handle:?}:{file_name}");
        let mut fs = open_protocol_exclusive::<SimpleFileSystem>(fs_handle)
            .map_err(|e| e.status())?;
        let file_handle = match fs.open_volume().map_err(|e| e.status())?.open(
            &file_name,
            FileMode::Read,
            FileAttribute::READ_ONLY,
        ) {
            Ok(file_handle) => file_handle,
            Err(e) => return {
                error!("Failed to find file '{file_name}': {e:?}");
                Err(Status::NOT_FOUND)
            }
        };
        let mut file = match file_handle.into_type()
        .expect(&format!("Failed to open file '{name}'")) {
            FileType::Regular(file) => file,
            FileType::Dir(_) => return {
                error!("File '{name}' is a directory");
                Err(Status::UNSUPPORTED)
            }
        };
        let mut info_vec = Vec::<u8>::new();
        
        // we try to get the metadata with a zero-sized buffer
        // this should throw BUFFER_TOO_SMALL and give us the needed size
        let info_result = file.get_info::<FileInfo>(info_vec.as_mut_slice());
        assert_eq!(info_result.status(), Status::BUFFER_TOO_SMALL);
        let info_size: usize = info_result.expect_err("metadata is 0 bytes").data()
        .expect("failed to get size of file metadata");
        info_vec.resize(info_size, 0);
        
        let size: usize = file.get_info::<FileInfo>(info_vec.as_mut_slice())
        .expect(&format!("Failed to get metadata of file '{name}'"))
        .file_size().try_into().unwrap();
        Ok(Self { name, file, size })
    }
    
    /// Read a whole file into memory and return the resulting allocation.
    ///
    /// (The difference to `TryInto<Vec<u8>>` is that the allocated memory
    /// is page-aligned and under 4GB.)
    pub(crate) fn try_into_allocation(
        mut self, allocator: &Rc<RefCell<SegmentAllocator>>, quirks: &BTreeSet<Quirk>,
    ) -> Result<Allocation, Status> {
        let mut allocation = Allocation::new_under_4gb(allocator, self.size, quirks)?;
        let read_size = self.file.read(allocation.as_mut_slice())
        .map_err(|e| {
            error!("Failed to read from file '{}': {:?}", self.name, e);
            e.status()
        })?;
        if read_size == self.size {
            Ok(allocation)
        } else {
            error!("Failed to fully read from file '{}", self.name);
            Err(Status::END_OF_FILE)
        }
    }
}

impl TryFrom<File<'_>> for Vec<u8> {
    type Error = Status;
    
    /// Read a whole file into memory and return the resulting byte vector.
    fn try_from(mut file: File) -> Result<Self, Self::Error> {
        // Vec::with_size would allocate enough space, but won't fill it with zeros.
        // file.read seems to need this.
        let mut content_vec = vec![0; file.size];
        let read_size = file.file.read(content_vec.as_mut_slice())
        .map_err(|e| {
            error!("Failed to read from file '{}': {:?}", file.name, e);
            e.status()
        })?;
        if read_size == file.size {
            Ok(content_vec)
        } else {
            error!("Failed to fully read from file '{}", file.name);
            Err(Status::END_OF_FILE)
        }
    }
}

fn char_slice_to_string(input: &[Char16]) -> CString16 {
    let mut chars: Vec<Char16> = input.to_vec();
    if !chars.ends_with(&[Char16::default()]) {
        chars.push(Char16::default());
    }
    CStr16::from_char16_with_nul(&chars)
        .unwrap()
        .to_owned()
}
