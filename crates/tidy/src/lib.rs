//! HTML checking and repair by libtidy (HTML Tidy), loaded when it is first
//! asked for.

mod ffi;

use ffi::{Api, Buffer};
use std::ffi::{CStr, CString, c_char};

/// Whether the system has the library.
pub fn available() -> bool {
    ffi::api().is_some()
}

/// The release date the library gives for itself.
pub fn release_date() -> Vec<u8> {
    // Safety: the function returns a constant string.
    ffi::api().map(|api| unsafe { bytes((api.tidyReleaseDate)()) }).unwrap_or_default()
}

/// As C sees the bytes: up to the first NUL.
fn c_string(text: &[u8]) -> CString {
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    CString::new(&text[..end]).unwrap_or_default()
}

/// The bytes of a C string that may be missing.
///
/// # Safety
/// `text` is null or ends with a NUL.
unsafe fn bytes(text: *const c_char) -> Vec<u8> {
    if text.is_null() {
        return Vec::new();
    }
    unsafe { CStr::from_ptr(text) }.to_bytes().to_vec()
}

/// A node of a parsed document. It is good until the document is parsed again.
#[derive(Clone, Copy)]
pub struct Node {
    node: ffi::NodePtr,
    document: ffi::Doc,
    generation: u64,
}

/// What an option holds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OptionType {
    Text,
    Integer,
    Boolean,
}

/// A configuration option the library knows.
#[derive(Clone, Copy)]
pub struct Setting {
    option: ffi::OptionPtr,
    id: std::ffi::c_int,
    pub kind: OptionType,
}

pub enum SettingValue {
    Text(Vec<u8>),
    Integer(u64),
    Boolean(bool),
}

/// What a node says about itself.
pub struct NodeInfo {
    pub text: Vec<u8>,
    pub name: Vec<u8>,
    pub kind: i64,
    pub line: i64,
    pub column: i64,
    pub proprietary: bool,
    /// The number of the tag.
    pub tag: i64,
    /// The names and values; empty without attributes.
    pub attributes: Vec<(Vec<u8>, Vec<u8>)>,
    pub has_attributes: bool,
    /// The node itself.
    pub node: Node,
}

/// A document with its settings and what was said about it.
pub struct Document {
    api: &'static Api,
    doc: ffi::Doc,
    /// Boxed: the library keeps its address.
    errors: Box<Buffer>,
    /// Counts the parses, each of which frees the nodes of the one before.
    generation: u64,
}

impl Drop for Document {
    fn drop(&mut self) {
        // Safety: both were made in `new` and are freed once.
        unsafe {
            (self.api.tidyRelease)(self.doc);
            (self.api.tidyBufFree)(&mut *self.errors);
        }
    }
}

// Safety, for the calls below: `doc` lives as long as the `Document`, and a
// node pointer is used only after `holds` found it in the present tree.
impl Document {
    /// `None` when the library is missing or refuses.
    pub fn new() -> Option<Document> {
        let api = ffi::api()?;
        let doc = unsafe { (api.tidyCreate)() };
        if doc.is_null() {
            return None;
        }
        let mut document = Document { api, doc, errors: Box::new(Buffer::zeroed()), generation: 0 };
        unsafe {
            (api.tidyBufInit)(&mut *document.errors);
            if (api.tidySetErrorBuffer)(doc, &mut *document.errors) != 0 {
                return None;
            }
        }
        Some(document)
    }

    /// Negative: the file could not be loaded; positive: it has errors.
    pub fn load_config(&mut self, path: &[u8]) -> i32 {
        let path = c_string(path);
        unsafe { (self.api.tidyLoadConfig)(self.doc, path.as_ptr()) }
    }

    pub fn set_encoding(&mut self, name: &[u8]) -> bool {
        let name = c_string(name);
        unsafe { (self.api.tidySetCharEncoding)(self.doc, name.as_ptr()) >= 0 }
    }

    /// Parses `data`, which is at most `u32::MAX` bytes long.
    pub fn parse(&mut self, data: &[u8]) -> bool {
        self.generation += 1;
        let mut data = data.to_vec();
        let Ok(length) = u32::try_from(data.len()) else {
            return false;
        };
        let mut input = Buffer::zeroed();
        unsafe {
            (self.api.tidyBufInit)(&mut input);
            (self.api.tidyBufAttach)(&mut input, data.as_mut_ptr(), length);
            let status = (self.api.tidyParseBuffer)(self.doc, &mut input);
            // The bytes stay ours.
            (self.api.tidyBufDetach)(&mut input);
            status >= 0
        }
    }

    pub fn clean_and_repair(&mut self) -> bool {
        unsafe { (self.api.tidyCleanAndRepair)(self.doc) >= 0 }
    }

    pub fn run_diagnostics(&mut self) -> bool {
        unsafe { (self.api.tidyRunDiagnostics)(self.doc) >= 0 }
    }

    /// The document written out, with the byte that ends it.
    pub fn save(&mut self) -> Vec<u8> {
        let mut output = Buffer::zeroed();
        unsafe {
            (self.api.tidyBufInit)(&mut output);
            (self.api.tidySaveBuffer)(self.doc, &mut output);
            let out = contents(&output);
            (self.api.tidyBufFree)(&mut output);
            out
        }
    }

    /// What was said so far, with the byte that ends it; `None` when nothing
    /// ever was.
    pub fn errors(&self) -> Option<Vec<u8>> {
        // Safety: the buffer holds `size` bytes.
        (!self.errors.bp.is_null()).then(|| unsafe { contents(&self.errors) })
    }

    pub fn status(&self) -> i64 {
        i64::from(unsafe { (self.api.tidyStatus)(self.doc) })
    }

    pub fn html_version(&self) -> i64 {
        i64::from(unsafe { (self.api.tidyDetectedHtmlVersion)(self.doc) })
    }

    pub fn is_xhtml(&self) -> bool {
        unsafe { (self.api.tidyDetectedXhtml)(self.doc) != 0 }
    }

    pub fn is_xml(&self) -> bool {
        unsafe { (self.api.tidyDetectedGenericXml)(self.doc) != 0 }
    }

    pub fn error_count(&self) -> i64 {
        i64::from(unsafe { (self.api.tidyErrorCount)(self.doc) })
    }

    pub fn warning_count(&self) -> i64 {
        i64::from(unsafe { (self.api.tidyWarningCount)(self.doc) })
    }

    pub fn access_count(&self) -> i64 {
        i64::from(unsafe { (self.api.tidyAccessWarningCount)(self.doc) })
    }

    pub fn config_count(&self) -> i64 {
        i64::from(unsafe { (self.api.tidyConfigErrorCount)(self.doc) })
    }

    fn setting_of(&self, option: ffi::OptionPtr) -> Option<Setting> {
        if option.is_null() {
            return None;
        }
        let (id, kind) = unsafe { ((self.api.tidyOptGetId)(option), (self.api.tidyOptGetType)(option)) };
        // `TidyOptionType`.
        let kind = match kind {
            0 => OptionType::Text,
            1 => OptionType::Integer,
            _ => OptionType::Boolean,
        };
        Some(Setting { option, id, kind })
    }

    pub fn setting(&self, name: &[u8]) -> Option<Setting> {
        let name = c_string(name);
        self.setting_of(unsafe { (self.api.tidyGetOptionByName)(self.doc, name.as_ptr()) })
    }

    /// Every option with its name, in the library's order.
    pub fn settings(&self) -> Vec<(Vec<u8>, Setting)> {
        let mut settings = Vec::new();
        let mut iterator = unsafe { (self.api.tidyGetOptionList)(self.doc) };
        while !iterator.is_null() {
            let option = unsafe { (self.api.tidyGetNextOption)(self.doc, &mut iterator) };
            if let Some(setting) = self.setting_of(option) {
                settings.push((unsafe { bytes((self.api.tidyOptGetName)(option)) }, setting));
            }
        }
        settings
    }

    /// Whether the option is one the library sets for itself.
    pub fn is_internal(&self, setting: Setting) -> bool {
        // The category's number differs between releases, so it is compared
        // with that of an option known to be internal.
        self.setting(b"doctype-mode").is_some_and(|internal| unsafe {
            (self.api.tidyOptGetCategory)(setting.option) == (self.api.tidyOptGetCategory)(internal.option)
        })
    }

    /// The library's description of the option.
    pub fn description(&self, setting: Setting) -> Option<Vec<u8>> {
        let text = unsafe { (self.api.tidyOptGetDoc)(self.doc, setting.option) };
        (!text.is_null()).then(|| unsafe { bytes(text) })
    }

    pub fn value(&self, setting: Setting) -> SettingValue {
        unsafe {
            match setting.kind {
                OptionType::Text => SettingValue::Text(bytes((self.api.tidyOptGetValue)(self.doc, setting.id))),
                OptionType::Integer => {
                    SettingValue::Integer(u64::from((self.api.tidyOptGetInt)(self.doc, setting.id)))
                }
                OptionType::Boolean => SettingValue::Boolean((self.api.tidyOptGetBool)(self.doc, setting.id) != 0),
            }
        }
    }

    /// Sets an option from its textual form.
    pub fn set_text(&mut self, setting: Setting, value: &[u8]) -> bool {
        let value = c_string(value);
        unsafe { (self.api.tidyOptSetValue)(self.doc, setting.id, value.as_ptr()) != 0 }
    }

    pub fn set_integer(&mut self, setting: Setting, value: i64) -> bool {
        unsafe { (self.api.tidyOptSetInt)(self.doc, setting.id, value as std::ffi::c_ulong) != 0 }
    }

    pub fn set_boolean(&mut self, setting: Setting, value: bool) -> bool {
        unsafe { (self.api.tidyOptSetBool)(self.doc, setting.id, value.into()) != 0 }
    }

    fn node(&self, node: ffi::NodePtr) -> Option<Node> {
        (!node.is_null()).then_some(Node { node, document: self.doc, generation: self.generation })
    }

    pub fn root(&self) -> Option<Node> {
        self.node(unsafe { (self.api.tidyGetRoot)(self.doc) })
    }

    pub fn html(&self) -> Option<Node> {
        self.node(unsafe { (self.api.tidyGetHtml)(self.doc) })
    }

    pub fn head(&self) -> Option<Node> {
        self.node(unsafe { (self.api.tidyGetHead)(self.doc) })
    }

    pub fn body(&self) -> Option<Node> {
        self.node(unsafe { (self.api.tidyGetBody)(self.doc) })
    }

    /// Whether the node is still in the tree: parsing again frees the nodes,
    /// and repairing may remove some.
    pub fn holds(&self, node: Node) -> bool {
        if node.document != self.doc || node.generation != self.generation {
            return false;
        }
        let mut waiting = vec![unsafe { (self.api.tidyGetRoot)(self.doc) }];
        while let Some(mut at) = waiting.pop() {
            while !at.is_null() {
                if at == node.node {
                    return true;
                }
                let child = unsafe { (self.api.tidyGetChild)(at) };
                if !child.is_null() {
                    waiting.push(child);
                }
                at = unsafe { (self.api.tidyGetNext)(at) };
            }
        }
        false
    }

    fn related(&self, node: Node, step: unsafe extern "C" fn(ffi::NodePtr) -> ffi::NodePtr) -> Option<Node> {
        if !self.holds(node) {
            return None;
        }
        self.node(unsafe { step(node.node) })
    }

    pub fn parent(&self, node: Node) -> Option<Node> {
        self.related(node, self.api.tidyGetParent)
    }

    pub fn first_child(&self, node: Node) -> Option<Node> {
        self.related(node, self.api.tidyGetChild)
    }

    pub fn next(&self, node: Node) -> Option<Node> {
        self.related(node, self.api.tidyGetNext)
    }

    pub fn previous(&self, node: Node) -> Option<Node> {
        self.related(node, self.api.tidyGetPrev)
    }

    /// The node's `TidyNodeType`, for a node the tree holds.
    pub fn kind(&self, node: Node) -> Option<i64> {
        self.holds(node).then(|| i64::from(unsafe { (self.api.tidyNodeGetType)(node.node) }))
    }

    /// The markup of the node, with the byte that ends it.
    pub fn text(&mut self, node: Node) -> Option<Vec<u8>> {
        if !self.holds(node) {
            return None;
        }
        self.markup(node.node)
    }

    /// `node` is in the tree.
    fn markup(&mut self, node: ffi::NodePtr) -> Option<Vec<u8>> {
        let mut output = Buffer::zeroed();
        unsafe {
            (self.api.tidyBufInit)(&mut output);
            let made = (self.api.tidyNodeGetText)(self.doc, node, &mut output) != 0;
            let out = made.then(|| contents(&output));
            (self.api.tidyBufFree)(&mut output);
            out
        }
    }

    /// Goes through the node and all below it, a node before its children:
    /// `Enter` with what a node says about itself, `Leave` once everything
    /// below it has been given. `false` when the node is no longer there.
    ///
    /// A document is as deep as its author likes, so this does not call
    /// itself.
    pub fn visit<E>(&mut self, node: Node, mut visit: impl FnMut(Step<NodeInfo>) -> Result<(), E>) -> Result<bool, E> {
        if !self.holds(node) {
            return Ok(false);
        }
        let api = self.api;
        let pointer = |found: ffi::NodePtr| (!found.is_null()).then_some(found);
        walk(
            node.node,
            // Safety: the nodes come from the tree, which nothing changes here.
            |at| pointer(unsafe { (api.tidyGetChild)(at) }),
            |at| pointer(unsafe { (api.tidyGetNext)(at) }),
            |step| match step {
                Step::Enter(at) => {
                    let info = self.describe(Node { node: at, ..node });
                    visit(Step::Enter(info))
                }
                Step::Leave => visit(Step::Leave),
            },
        )?;
        Ok(true)
    }

    /// `node` is in the tree.
    fn describe(&mut self, node: Node) -> NodeInfo {
        let at = node.node;
        let text = self.markup(at).unwrap_or_default();
        let mut attributes = Vec::new();
        unsafe {
            let first = (self.api.tidyAttrFirst)(at);
            let mut attribute = first;
            while !attribute.is_null() {
                let name = (self.api.tidyAttrName)(attribute);
                if !name.is_null() {
                    attributes.push((bytes(name), bytes((self.api.tidyAttrValue)(attribute))));
                }
                attribute = (self.api.tidyAttrNext)(attribute);
            }
            NodeInfo {
                text,
                name: bytes((self.api.tidyNodeGetName)(at)),
                kind: i64::from((self.api.tidyNodeGetType)(at)),
                line: i64::from((self.api.tidyNodeLine)(at)),
                column: i64::from((self.api.tidyNodeColumn)(at)),
                proprietary: (self.api.tidyNodeIsProp)(self.doc, at) != 0,
                tag: i64::from((self.api.tidyNodeGetId)(at)),
                attributes,
                has_attributes: !first.is_null(),
                node,
            }
        }
    }
}

/// One step of going through a tree.
pub enum Step<T> {
    Enter(T),
    /// Everything below the node entered last and not yet left is done.
    Leave,
}

/// Goes from `root` through all below it, with a list of its own for the way
/// back up instead of the program's stack. The neighbours of `root` are left
/// alone.
fn walk<N: Copy, E>(
    root: N,
    first_child: impl Fn(N) -> Option<N>,
    next: impl Fn(N) -> Option<N>,
    mut visit: impl FnMut(Step<N>) -> Result<(), E>,
) -> Result<(), E> {
    let mut above = Vec::new();
    let mut at = root;
    loop {
        visit(Step::Enter(at))?;
        if let Some(child) = first_child(at) {
            above.push(at);
            at = child;
            continue;
        }
        loop {
            visit(Step::Leave)?;
            let Some(&parent) = above.last() else {
                return Ok(());
            };
            if let Some(sibling) = next(at) {
                at = sibling;
                break;
            }
            above.pop();
            at = parent;
        }
    }
}

/// The bytes a buffer holds.
///
/// # Safety
/// `bp` is null or points to `size` bytes.
unsafe fn contents(buffer: &Buffer) -> Vec<u8> {
    if buffer.bp.is_null() {
        return Vec::new();
    }
    unsafe { std::slice::from_raw_parts(buffer.bp, buffer.size as usize) }.to_vec()
}

#[cfg(test)]
mod tests {
    use super::{Step, walk};

    /// The nodes are numbers; `tree` gives the first child and the neighbour.
    fn steps(root: usize, tree: impl Fn(usize) -> (Option<usize>, Option<usize>)) -> Vec<Option<usize>> {
        let mut seen = Vec::new();
        let done: Result<(), ()> = walk(
            root,
            |at| tree(at).0,
            |at| tree(at).1,
            |step| {
                seen.push(match step {
                    Step::Enter(at) => Some(at),
                    Step::Leave => None,
                });
                Ok(())
            },
        );
        assert!(done.is_ok());
        seen
    }

    #[test]
    fn parents_come_before_children_and_the_neighbours_of_the_root_are_left() {
        // 0 holds 1 and 3, 1 holds 2; 4 follows 0.
        let tree = |at| [(Some(1), Some(4)), (Some(2), Some(3)), (None, None), (None, None), (None, None)][at];
        let seen = steps(0, tree);
        assert_eq!(seen, [Some(0), Some(1), Some(2), None, None, Some(3), None, None]);
    }

    #[test]
    fn a_very_deep_tree_needs_no_stack() {
        const DEPTH: usize = 1_000_000;
        let small = std::thread::Builder::new().stack_size(64 * 1024);
        let seen = small.spawn(|| steps(0, |at| ((at + 1 < DEPTH).then(|| at + 1), None)).len());
        assert_eq!(seen.expect("thread").join().expect("walked"), 2 * DEPTH);
    }
}
