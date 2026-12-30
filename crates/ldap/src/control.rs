//! Controls: what goes with a request or comes with an answer, and the
//! values of those libldap knows how to write and read.

use crate::ffi::{self, Api, BerVal, Controls, LdapControl, api};
use crate::{Connection, OTHER, SUCCESS, berval, bytes, c_string, take_text, text};
use std::ffi::{CString, c_char, c_int};
use std::ptr;

const LBER_USE_DER: c_int = 1;
const PP_NO_ERROR: c_int = 65535;

#[derive(Clone)]
pub struct Control {
    pub oid: Vec<u8>,
    pub critical: bool,
    pub value: Option<Vec<u8>>,
}

pub struct SortKey {
    pub attribute: Vec<u8>,
    pub rule: Option<Vec<u8>>,
    pub reverse: bool,
}

/// Which part of a sorted list is wanted (virtual list view).
pub struct Vlv {
    pub before: c_int,
    pub after: c_int,
    /// The value to look for; without one, `offset` and `count` place it.
    pub value: Option<Vec<u8>>,
    pub offset: c_int,
    pub count: c_int,
    pub context: Option<Vec<u8>>,
}

/// The names and values of the attributes of an entry.
pub type Attributes = Vec<(Vec<u8>, Vec<Vec<u8>>)>;

/// The value of a control from a server. `None` inside is a value that could
/// not be read.
pub enum Decoded {
    PasswordPolicy(Option<(c_int, c_int, Option<c_int>)>),
    /// The estimated size and the cookie.
    Paged(Option<(c_int, Vec<u8>)>),
    /// The entry as it was before or after a write.
    Read(Option<(Vec<u8>, Attributes)>),
    /// The result code and the attribute that failed.
    Sorted(Option<(c_int, Option<Vec<u8>>)>),
    /// Target, count, result code and context.
    Vlv(Option<(c_int, c_int, c_int, Option<Vec<u8>>)>),
    Other(Option<Vec<u8>>),
}

/// Runs `call` with the controls as the library reads them: null for none.
pub(crate) fn lend<R>(controls: Option<&[Control]>, call: impl FnOnce(Controls) -> R) -> R {
    let Some(controls) = controls else {
        return call(ptr::null_mut());
    };
    let oids: Vec<CString> = controls.iter().map(|c| c_string(&c.oid)).collect();
    let mut all: Vec<LdapControl> = controls
        .iter()
        .zip(&oids)
        .map(|(control, oid)| LdapControl {
            oid: oid.as_ptr().cast_mut(),
            value: berval(control.value.as_deref()),
            critical: control.critical.into(),
        })
        .collect();
    let mut list: Vec<*mut LdapControl> = all.iter_mut().map(|c| c as *mut LdapControl).collect();
    list.push(ptr::null_mut());
    call(list.as_mut_ptr())
}

/// Copies the library's controls and frees them.
///
/// # Safety
/// `list` is null or a list of controls the library allocated.
pub(crate) unsafe fn take(api: &Api, list: Controls) -> Vec<Control> {
    let mut all = Vec::new();
    if list.is_null() {
        return all;
    }
    unsafe {
        let mut at = list;
        while !(*at).is_null() {
            let control = &**at;
            all.push(Control {
                oid: text(control.oid).unwrap_or_default(),
                critical: control.critical != 0,
                value: (!control.value.val.is_null()).then(|| bytes(&control.value)),
            });
            at = at.add(1);
        }
        (api.ldap_controls_free)(list);
    }
    all
}

/// Copies a value the library wrote and frees it.
///
/// # Safety
/// `value` is empty or holds bytes the library allocated.
unsafe fn take_value(api: &Api, value: BerVal) -> Vec<u8> {
    let copy = unsafe { bytes(&value) };
    if !value.val.is_null() {
        unsafe { (api.ber_memfree)(value.val.cast()) };
    }
    copy
}

fn encoded(api: &Api, code: c_int, value: BerVal) -> Result<Vec<u8>, c_int> {
    let copy = unsafe { take_value(api, value) };
    if code == SUCCESS { Ok(copy) } else { Err(code) }
}

/// The attributes wanted by the controls that read an entry around a write.
pub fn attribute_list(attributes: &[Vec<u8>]) -> Option<Vec<u8>> {
    let api = api()?;
    let names: Vec<CString> = attributes.iter().map(|a| c_string(a)).collect();
    let mut list: Vec<*const c_char> = names.iter().map(|n| n.as_ptr()).collect();
    list.push(ptr::null());
    // The element is written into, flattened and freed here.
    unsafe {
        let ber = (api.ber_alloc_t)(LBER_USE_DER);
        if ber.is_null() {
            return None;
        }
        let mut value = berval(None);
        let written = (api.ber_printf)(ber, c"{v}".as_ptr(), list.as_ptr()) != -1
            && (api.ber_flatten2)(ber, &mut value, 1) >= 0;
        (api.ber_free)(ber, 1);
        written.then(|| take_value(api, value))
    }
}

/// The value of the control that returns only the values matching a filter.
/// The error says whether the filter itself was at fault.
pub fn values_filter(filter: &[u8]) -> Result<Vec<u8>, bool> {
    let api = api().ok_or(false)?;
    let filter = c_string(filter);
    unsafe {
        let ber = (api.ber_alloc_t)(LBER_USE_DER);
        if ber.is_null() {
            return Err(false);
        }
        let mut value = berval(None);
        let result = if (api.ldap_put_vrFilter)(ber, filter.as_ptr()) == -1 {
            Err(true)
        } else if (api.ber_flatten2)(ber, &mut value, 1) == -1 {
            Err(false)
        } else {
            Ok(take_value(api, value))
        };
        (api.ber_free)(ber, 1);
        result
    }
}

impl Connection {
    pub fn page_value(&self, size: c_int, cookie: &[u8]) -> Result<Vec<u8>, c_int> {
        let mut cookie = berval(Some(cookie));
        let mut value = berval(None);
        let code = unsafe { (self.api.ldap_create_page_control_value)(self.ld, size, &mut cookie, &mut value) };
        encoded(self.api, code, value)
    }

    pub fn assertion_value(&self, filter: &[u8]) -> Result<Vec<u8>, c_int> {
        // An earlier failure of the session is not this one.
        self.set_int(0x31, SUCCESS);
        let filter = c_string(filter);
        let mut value = berval(None);
        let code = unsafe {
            (self.api.ldap_create_assertion_control_value)(self.ld, filter.as_ptr().cast_mut(), &mut value)
        };
        encoded(self.api, code, value)
    }

    pub fn sort_value(&self, keys: &[SortKey]) -> Result<Vec<u8>, c_int> {
        let names: Vec<(CString, Option<CString>)> =
            keys.iter().map(|k| (c_string(&k.attribute), k.rule.as_deref().map(c_string))).collect();
        let mut all: Vec<ffi::SortKey> = keys
            .iter()
            .zip(&names)
            .map(|(key, (attribute, rule))| ffi::SortKey {
                attribute: attribute.as_ptr().cast_mut(),
                rule: rule.as_ref().map_or(ptr::null_mut(), |r| r.as_ptr().cast_mut()),
                reverse: key.reverse.into(),
            })
            .collect();
        let mut list: Vec<*mut ffi::SortKey> = all.iter_mut().map(|k| k as *mut ffi::SortKey).collect();
        list.push(ptr::null_mut());
        let mut value = berval(None);
        let code = unsafe { (self.api.ldap_create_sort_control_value)(self.ld, list.as_mut_ptr(), &mut value) };
        encoded(self.api, code, value)
    }

    pub fn vlv_value(&self, view: &Vlv) -> Result<Vec<u8>, c_int> {
        let mut wanted = berval(view.value.as_deref());
        let mut context = berval(view.context.as_deref());
        let mut info = ffi::VlvInfo {
            version: 1,
            before: view.before,
            after: view.after,
            offset: view.offset,
            count: view.count,
            value: if view.value.is_some() { &raw mut wanted } else { ptr::null_mut() },
            context: if view.context.is_some() { &raw mut context } else { ptr::null_mut() },
            extra: ptr::null_mut(),
        };
        let mut value = berval(None);
        let code = unsafe { (self.api.ldap_create_vlv_control_value)(self.ld, &mut info, &mut value) };
        encoded(self.api, code, value)
    }

    pub fn decode(&self, control: &Control) -> Decoded {
        let present = control.value.as_ref().is_some_and(|v| !v.is_empty());
        lend(Some(std::slice::from_ref(control)), |list| {
            // `lend` made a list of this one control.
            let raw = unsafe { *list };
            match control.oid.as_slice() {
                b"1.3.6.1.4.1.42.2.27.8.5.1" => Decoded::PasswordPolicy(self.password_policy(raw)),
                b"1.2.840.113556.1.4.319" => Decoded::Paged(present.then(|| self.paged(raw)).flatten()),
                b"1.3.6.1.1.13.1" | b"1.3.6.1.1.13.2" => Decoded::Read(self.read_entry(raw)),
                b"1.2.840.113556.1.4.474" => Decoded::Sorted(present.then(|| self.sorted(raw)).flatten()),
                b"2.16.840.1.113730.3.4.10" => Decoded::Vlv(present.then(|| self.viewed(raw)).flatten()),
                _ => Decoded::Other(control.value.clone().filter(|_| present)),
            }
        })
    }

    fn password_policy(&self, raw: *mut LdapControl) -> Option<(c_int, c_int, Option<c_int>)> {
        let (mut expire, mut grace, mut error) = (0, 0, PP_NO_ERROR);
        let code = unsafe {
            (self.api.ldap_parse_passwordpolicy_control)(self.ld, raw, &mut expire, &mut grace, &mut error)
        };
        (code == SUCCESS).then(|| (expire, grace, (error != PP_NO_ERROR).then_some(error)))
    }

    fn paged(&self, raw: *mut LdapControl) -> Option<(c_int, Vec<u8>)> {
        let mut size = 0;
        let mut cookie = berval(None);
        let code = unsafe { (self.api.ldap_parse_pageresponse_control)(self.ld, raw, &mut size, &mut cookie) };
        let cookie = unsafe { take_value(self.api, cookie) };
        (code == SUCCESS).then_some((size, cookie))
    }

    fn sorted(&self, raw: *mut LdapControl) -> Option<(c_int, Option<Vec<u8>>)> {
        let mut error = OTHER;
        let mut attribute = ptr::null_mut();
        let code = unsafe { (self.api.ldap_parse_sortresponse_control)(self.ld, raw, &mut error, &mut attribute) };
        let attribute = unsafe { take_text(self.api, attribute) };
        (code == SUCCESS).then_some((error, attribute))
    }

    fn viewed(&self, raw: *mut LdapControl) -> Option<(c_int, c_int, c_int, Option<Vec<u8>>)> {
        let (mut target, mut count, mut error) = (0, 0, 0);
        let mut context: *mut BerVal = ptr::null_mut();
        let code = unsafe {
            (self.api.ldap_parse_vlvresponse_control)(self.ld, raw, &mut target, &mut count, &mut context, &mut error)
        };
        let copy = (!context.is_null()).then(|| unsafe { bytes(&*context) });
        if !context.is_null() {
            unsafe { (self.api.ber_bvfree)(context) };
        }
        (code == SUCCESS).then_some((target, count, error, copy))
    }

    fn read_entry(&self, raw: *mut LdapControl) -> Option<(Vec<u8>, Attributes)> {
        const LBER_ERROR: std::ffi::c_ulong = std::ffi::c_ulong::MAX;
        // The element is read from the control's value, which outlives it, and
        // each format names the out parameters that are given.
        unsafe {
            let ber = (self.api.ber_init)(&mut (*raw).value);
            if ber.is_null() {
                return None;
            }
            let mut name = berval(None);
            if (self.api.ber_scanf)(ber, c"{m{".as_ptr(), &raw mut name) == LBER_ERROR {
                (self.api.ber_free)(ber, 1);
                return None;
            }
            let dn = bytes(&name);
            let mut attributes = Attributes::new();
            while (self.api.ber_scanf)(ber, c"{m".as_ptr(), &raw mut name) != LBER_ERROR {
                let mut values: *mut BerVal = ptr::null_mut();
                if (self.api.ber_scanf)(ber, c"[W]".as_ptr(), &raw mut values) == LBER_ERROR || values.is_null() {
                    break;
                }
                let mut all = Vec::new();
                let mut at = values;
                while !(*at).val.is_null() {
                    all.push(bytes(&*at));
                    at = at.add(1);
                }
                (self.api.ber_bvarray_free)(values);
                attributes.push((bytes(&name), all));
            }
            (self.api.ber_free)(ber, 1);
            Some((dn, attributes))
        }
    }
}
