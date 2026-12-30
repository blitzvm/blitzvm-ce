//! The declarations of libtidy (tidy.h, tidybuffio.h) and their loading.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use std::sync::OnceLock;

pub type Doc = *mut c_void;
pub type NodePtr = *mut c_void;
pub type AttrPtr = *mut c_void;
pub type OptionPtr = *mut c_void;
pub type Iterator = *mut c_void;

/// `TidyBuffer`.
#[repr(C)]
pub struct Buffer {
    allocator: *mut c_void,
    pub bp: *mut u8,
    pub size: c_uint,
    allocated: c_uint,
    next: c_uint,
}

impl Buffer {
    pub fn zeroed() -> Buffer {
        Buffer { allocator: std::ptr::null_mut(), bp: std::ptr::null_mut(), size: 0, allocated: 0, next: 0 }
    }
}

/// The names the library goes by on the systems that package it.
const NAMES: [&str; 6] =
    ["libtidy.so.58", "libtidy.so.5deb1", "libtidy.so.5", "libtidy.so", "libtidy.58.dylib", "libtidy.dylib"];

macro_rules! api {
    ($($name:ident($($argument:ty),*) $(-> $result:ty)?;)*) => {
        #[allow(non_snake_case)]
        pub struct Api {
            $(pub $name: unsafe extern "C" fn($($argument),*) $(-> $result)?,)*
            /// Keeps the functions above loaded.
            _library: blitz_library::Library,
        }

        impl Api {
            /// # Safety
            /// The library is libtidy, whose functions have these types.
            unsafe fn from(library: blitz_library::Library) -> Option<Api> {
                unsafe {
                    Some(Api {
                        $($name: library.get(stringify!($name))?,)*
                        _library: library,
                    })
                }
            }
        }
    };
}

api! {
    tidyCreate() -> Doc;
    tidyRelease(Doc);
    tidyReleaseDate() -> *const c_char;
    tidySetErrorBuffer(Doc, *mut Buffer) -> c_int;
    tidyLoadConfig(Doc, *const c_char) -> c_int;
    tidySetCharEncoding(Doc, *const c_char) -> c_int;
    tidyBufInit(*mut Buffer);
    tidyBufFree(*mut Buffer);
    tidyBufAttach(*mut Buffer, *mut u8, c_uint);
    tidyBufDetach(*mut Buffer);
    tidyParseBuffer(Doc, *mut Buffer) -> c_int;
    tidyCleanAndRepair(Doc) -> c_int;
    tidyRunDiagnostics(Doc) -> c_int;
    tidySaveBuffer(Doc, *mut Buffer) -> c_int;
    tidyStatus(Doc) -> c_int;
    tidyDetectedHtmlVersion(Doc) -> c_int;
    tidyDetectedXhtml(Doc) -> c_int;
    tidyDetectedGenericXml(Doc) -> c_int;
    tidyErrorCount(Doc) -> c_uint;
    tidyWarningCount(Doc) -> c_uint;
    tidyAccessWarningCount(Doc) -> c_uint;
    tidyConfigErrorCount(Doc) -> c_uint;
    tidyGetOptionByName(Doc, *const c_char) -> OptionPtr;
    tidyGetOptionList(Doc) -> Iterator;
    tidyGetNextOption(Doc, *mut Iterator) -> OptionPtr;
    tidyOptGetId(OptionPtr) -> c_int;
    tidyOptGetName(OptionPtr) -> *const c_char;
    tidyOptGetType(OptionPtr) -> c_int;
    tidyOptGetCategory(OptionPtr) -> c_int;
    tidyOptGetDoc(Doc, OptionPtr) -> *const c_char;
    tidyOptGetValue(Doc, c_int) -> *const c_char;
    tidyOptGetInt(Doc, c_int) -> c_ulong;
    tidyOptGetBool(Doc, c_int) -> c_int;
    tidyOptSetValue(Doc, c_int, *const c_char) -> c_int;
    tidyOptSetInt(Doc, c_int, c_ulong) -> c_int;
    tidyOptSetBool(Doc, c_int, c_int) -> c_int;
    tidyGetRoot(Doc) -> NodePtr;
    tidyGetHtml(Doc) -> NodePtr;
    tidyGetHead(Doc) -> NodePtr;
    tidyGetBody(Doc) -> NodePtr;
    tidyGetParent(NodePtr) -> NodePtr;
    tidyGetChild(NodePtr) -> NodePtr;
    tidyGetNext(NodePtr) -> NodePtr;
    tidyGetPrev(NodePtr) -> NodePtr;
    tidyAttrFirst(NodePtr) -> AttrPtr;
    tidyAttrNext(AttrPtr) -> AttrPtr;
    tidyAttrName(AttrPtr) -> *const c_char;
    tidyAttrValue(AttrPtr) -> *const c_char;
    tidyNodeGetType(NodePtr) -> c_int;
    tidyNodeGetName(NodePtr) -> *const c_char;
    tidyNodeGetText(Doc, NodePtr, *mut Buffer) -> c_int;
    tidyNodeGetId(NodePtr) -> c_int;
    tidyNodeIsProp(Doc, NodePtr) -> c_int;
    tidyNodeLine(NodePtr) -> c_uint;
    tidyNodeColumn(NodePtr) -> c_uint;
}

/// The library, loaded on first use; `None` when the system has none.
pub fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        NAMES.iter().find_map(|name| {
            // Loading libtidy runs no code that expects anything of the
            // program.
            let library = blitz_library::Library::open(name.as_bytes()).ok()?;
            unsafe { Api::from(library) }
        })
    })
    .as_ref()
}
