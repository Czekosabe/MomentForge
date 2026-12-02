//! Read-only dump of the attributes that Media Foundation exposes for a file (Task 008, L-39): presentation descriptor and every stream descriptor of the
//! media source behind a Source Reader, plus the order in which the Source Reader lists the streams. Used to find out WHICH container identifiers exist
//! (track id, name, language) and in WHICH order the backend enumerates tracks. EXPERIMENTAL; COM code with SAFETY comments (docs/UNSAFE_INVENTORY.md).

#![allow(unsafe_code)]

use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaSource, IMFMediaType, IMFPresentationDescriptor, IMFSourceReader,
    IMFStreamDescriptor, MF_PD_DURATION, MF_SD_LANGUAGE, MF_SD_MUTUALLY_EXCLUSIVE, MF_SD_PROTECTED,
    MF_SD_STREAM_NAME, MF_SOURCE_READER_MEDIASOURCE,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Variant::{VT_BLOB, VT_CLSID, VT_I4, VT_I8, VT_LPWSTR, VT_UI4, VT_UI8};
use windows::core::{GUID, Interface};

use crate::media::open_reader_for_probe;

fn known_key(g: &GUID) -> Option<&'static str> {
    // SAFETY: reading constants (plain GUID values).
    let table: [(&GUID, &'static str); 5] = [
        (&MF_SD_LANGUAGE, "MF_SD_LANGUAGE"),
        (&MF_SD_STREAM_NAME, "MF_SD_STREAM_NAME"),
        (&MF_SD_MUTUALLY_EXCLUSIVE, "MF_SD_MUTUALLY_EXCLUSIVE"),
        (&MF_SD_PROTECTED, "MF_SD_PROTECTED"),
        (&MF_PD_DURATION, "MF_PD_DURATION"),
    ];
    table.iter().find(|(k, _)| *k == g).map(|(_, n)| *n)
}

fn guid_text(g: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7]
    )
}

/// Every attribute of `attrs` as `(key, value)` text pairs (`key` is a well-known name or the GUID).
fn dump(attrs: &IMFAttributes) -> Vec<(String, String)> {
    let mut out = Vec::new();
    // SAFETY: valid attribute store.
    let n = unsafe { attrs.GetCount() }.unwrap_or(0);
    for i in 0..n {
        let mut key = GUID::zeroed();
        let mut val = PROPVARIANT::default();
        // SAFETY: valid store; `key` and `val` are live locals (the PROPVARIANT owns any allocation and frees it on drop).
        if unsafe { attrs.GetItemByIndex(i, &mut key, Some(&mut val)) }.is_err() {
            continue;
        }
        // SAFETY: the union member is read only after the type tag says which member is valid.
        let text = unsafe {
            let inner = &val.Anonymous.Anonymous;
            let v = &inner.Anonymous;
            if inner.vt == VT_UI4 {
                format!("u32 {}", v.ulVal)
            } else if inner.vt == VT_I4 {
                format!("i32 {}", v.lVal)
            } else if inner.vt == VT_UI8 {
                format!(
                    "u64 {} (hi {} lo {})",
                    v.uhVal,
                    v.uhVal >> 32,
                    v.uhVal as u32
                )
            } else if inner.vt == VT_I8 {
                format!("i64 {}", v.hVal)
            } else if inner.vt == VT_LPWSTR {
                format!("str '{}'", v.pwszVal.to_string().unwrap_or_default())
            } else if inner.vt == VT_CLSID && !v.puuid.is_null() {
                format!("guid {}", guid_text(&*v.puuid))
            } else if inner.vt == VT_BLOB {
                format!("blob {} bytes", v.blob.cbSize)
            } else {
                format!("vt {}", inner.vt.0)
            }
        };
        let name = known_key(&key).map_or_else(|| guid_text(&key), str::to_string);
        out.push((name, text));
    }
    out
}

/// One stream as the media source reports it.
#[derive(Debug, Clone)]
pub struct SourceStream {
    /// Position in the presentation descriptor (the order the media source enumerates streams).
    pub position: u32,
    /// Whether the source selects it by default.
    pub selected_by_default: bool,
    /// Stream descriptor attributes (key, value).
    pub stream_attributes: Vec<(String, String)>,
    /// Attributes of the current native media type of the stream.
    pub media_type_attributes: Vec<(String, String)>,
}

/// What the backend exposes for a file.
#[derive(Debug, Clone)]
pub struct SourceDump {
    /// Presentation descriptor attributes.
    pub presentation_attributes: Vec<(String, String)>,
    /// Streams in the order the media source lists them.
    pub streams: Vec<SourceStream>,
}

/// Dumps the media-source view of `path`.
pub fn dump_source(path: &str) -> Result<SourceDump, String> {
    let reader: IMFSourceReader = open_reader_for_probe(path)?;
    let mut raw = std::ptr::null_mut::<std::ffi::c_void>();
    // SAFETY: valid reader; `raw` is a live out-pointer that receives an owned reference of the requested interface.
    unsafe {
        reader.GetServiceForStream(
            MF_SOURCE_READER_MEDIASOURCE.0 as u32,
            &GUID::zeroed(),
            &IMFMediaSource::IID,
            &mut raw,
        )
    }
    .map_err(|e| format!("GetServiceForStream(media source): {e}"))?;
    if raw.is_null() {
        return Err("no media source".into());
    }
    // SAFETY: the call returned an owned reference of the requested interface.
    let source = unsafe { IMFMediaSource::from_raw(raw) };
    // SAFETY: valid source.
    let pd: IMFPresentationDescriptor = unsafe { source.CreatePresentationDescriptor() }
        .map_err(|e| format!("CreatePresentationDescriptor: {e}"))?;
    let pd_attrs: IMFAttributes = pd.cast().map_err(|e| format!("pd attributes: {e}"))?;
    let presentation_attributes = dump(&pd_attrs);
    // SAFETY: valid descriptor.
    let count = unsafe { pd.GetStreamDescriptorCount() }.map_err(|e| format!("count: {e}"))?;
    let mut streams = Vec::new();
    for i in 0..count {
        let mut selected = windows::core::BOOL::default();
        let mut sd_out: Option<IMFStreamDescriptor> = None;
        // SAFETY: valid descriptor; `selected` and `sd_out` are live locals.
        unsafe { pd.GetStreamDescriptorByIndex(i, &mut selected, &mut sd_out) }
            .map_err(|e| format!("stream descriptor {i}: {e}"))?;
        let sd = sd_out.ok_or("no stream descriptor")?;
        let sd_attrs: IMFAttributes = sd.cast().map_err(|e| format!("sd attributes: {e}"))?;
        // SAFETY: valid descriptor; handler and media type are plain queries.
        let mt_attrs = unsafe {
            sd.GetMediaTypeHandler()
                .and_then(|h| h.GetCurrentMediaType())
                .ok()
                .and_then(|mt: IMFMediaType| mt.cast::<IMFAttributes>().ok())
        }
        .map(|a| dump(&a))
        .unwrap_or_default();
        streams.push(SourceStream {
            position: i,
            selected_by_default: selected.as_bool(),
            stream_attributes: dump(&sd_attrs),
            media_type_attributes: mt_attrs,
        });
    }
    Ok(SourceDump {
        presentation_attributes,
        streams,
    })
}
