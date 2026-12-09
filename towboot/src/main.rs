#![no_std]
#![no_main]
#![feature(map_try_insert)]
#![feature(pointer_is_aligned_to)]

//! towboot – a bootloader for Multiboot kernels on UEFI systems

extern crate alloc;

use core::str::FromStr;
use core::time::Duration;
use alloc::borrow::ToOwned;
use alloc::string::ToString;

use uefi::prelude::*;
use uefi::boot::{get_handle_for_protocol, image_handle, open_protocol_exclusive, stall};
use uefi::fs::PathBuf;
use uefi::data_types::CString16;
use uefi::proto::device_path::text::{AllowShortcuts, DisplayOnly};
use uefi::proto::loaded_image::{LoadedImage, LoadOptionsError};
use uefi::proto::shell::Shell;

use log::{debug, info, warn, error};

mod boot;
mod config;
mod file;
mod mem;
mod menu;

#[entry]
/// This is the main function. Startup happens here.
fn main() -> Status {
    uefi::helpers::init().expect("Failed to initialize utilities");
    log::set_max_level(log::LevelFilter::Info);

    // get information about the way we were loaded
    // the interesting thing here is the partition handle
    let loaded_image = open_protocol_exclusive::<LoadedImage>(image_handle())
        .expect("Failed to open loaded image protocol");

    // get the load options
    let load_options = match loaded_image.load_options_as_cstr16() {
        Ok(s) => {
            debug!("got load options: {s:}");
            Some(s.to_string())
        }
        Err(LoadOptionsError::NotSet) => {
            debug!("got no load options");
            None
        }
        Err(e) => {
            warn!("failed to get load options: {e:?}");
            warn!("assuming there were none");
            None
        }
    };

    // get the filesystem
    let image_fs_handle = loaded_image.device().expect("the image to be loaded from a device");
    // get the current directory from the shell, else assume use the folder where we are placed at
    let cwd: PathBuf = get_handle_for_protocol::<Shell>()
        .and_then(open_protocol_exclusive::<Shell>)
        .and_then(|shell| shell.current_dir(None).map(CString16::from))
        .unwrap_or_else(|e| {
            debug!("failed to get current directory from the shell ({e:?}), trying to get the path of the towboot binary");
            loaded_image
                .file_path()
                .map(|dp|
                    PathBuf::from(dp
                        .to_string16(DisplayOnly(false), AllowShortcuts(true))
                        .expect("failed to format path of the towboot binary")
                    )
                        .parent()
                        .unwrap_or_default() // root directory
                        .to_cstr16()
                        .to_owned()
                )
                .unwrap_or_else(|| {
                    warn!("failed to get current directory from the path of the towboot binary, assuming \\");
                    CString16::new()
                })
        })
        .into();

    let mut config = match config::get(
        image_fs_handle, &cwd, load_options.as_deref().unwrap_or_default(),
    ) {
        Ok(Some(c)) => c,
        Ok(None) => return Status::SUCCESS,
        Err(e) => {
            error!("failed to get config: {e:?}");
            return Status::INVALID_PARAMETER;
        }
    };
    if let Some(level) = &config.log_level {
        if let Ok(level) = log::LevelFilter::from_str(level) {
            log::set_max_level(level);
        } else {
            warn!("'{level}' is not a valid log level, using default");
        }
    }
    // resolve paths relative to the config file itself
    if let Some(config_parent) = PathBuf::from(
        CString16::try_from(config.src.as_str())
            .expect("paths to be valid strings")
    ).parent() {
        for path in config.needed_files() {
            if path.starts_with('\\') {
                continue;
            }
            let mut buf = config_parent.clone();
            buf.push(PathBuf::from(CString16::try_from(path.as_str())
                .expect("paths to be valid strings")
            ));
            *path = buf.to_string();
        }
    }
    debug!("config: {config:?}");
    let entry_to_boot = menu::choose(&config);
    debug!("okay, trying to load {entry_to_boot:?}");
    info!("loading {entry_to_boot}...");
    
    match boot::PreparedEntry::new(entry_to_boot, image_fs_handle, &cwd) {
        Ok(e) => {
            info!("booting {entry_to_boot}...");
            e.boot();
        },
        Err(e) => {
            error!("failed to prepare the entry: {e:?}");
            stall(Duration::from_secs(10));
            e // give up
            // TODO: perhaps redisplay the menu or something like that
        },
    }
}
