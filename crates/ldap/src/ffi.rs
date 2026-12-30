//! The functions of libldap, and of liblber behind it, found at run time.

use blitz_library::Library;
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
use std::sync::OnceLock;

/// `LDAP`, `LDAPMessage` and `BerElement`, which are never looked into.
pub type Ld = *mut c_void;
pub type Msg = *mut c_void;
pub type Ber = *mut c_void;
pub type Text = *const c_char;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct BerVal {
    pub len: c_ulong,
    pub val: *mut c_char,
}

#[repr(C)]
pub struct LdapControl {
    pub oid: *mut c_char,
    pub value: BerVal,
    pub critical: c_char,
}

#[repr(C)]
pub struct LdapMod {
    pub op: c_int,
    pub attribute: *mut c_char,
    pub values: *mut *mut BerVal,
}

#[repr(C)]
pub struct SortKey {
    pub attribute: *mut c_char,
    pub rule: *mut c_char,
    pub reverse: c_int,
}

#[repr(C)]
pub struct VlvInfo {
    pub version: c_int,
    pub before: c_int,
    pub after: c_int,
    pub offset: c_int,
    pub count: c_int,
    pub value: *mut BerVal,
    pub context: *mut BerVal,
    pub extra: *mut c_void,
}

/// One question of a SASL mechanism, as libsasl2 lays it out.
#[repr(C)]
pub struct Interact {
    pub id: c_ulong,
    pub challenge: Text,
    pub prompt: Text,
    pub default: Text,
    pub result: *const c_void,
    pub len: c_uint,
}

pub type Controls = *mut *mut LdapControl;
pub type RebindProc = unsafe extern "C" fn(Ld, Text, c_ulong, c_int, *mut c_void) -> c_int;
pub type InteractProc = unsafe extern "C" fn(Ld, c_uint, *mut c_void, *mut c_void) -> c_int;

// The fields keep the names the library gives its functions.
macro_rules! functions {
    ($($name:ident($($argument:ty),*) $(-> $result:ty)?;)*) => {
        #[allow(non_snake_case)]
        pub struct Api {
            $(pub $name: unsafe extern "C" fn($($argument),*) $(-> $result)?,)*
            pub ber_printf: unsafe extern "C" fn(Ber, Text, ...) -> c_int,
            pub ber_scanf: unsafe extern "C" fn(Ber, Text, ...) -> c_ulong,
            /// Keeps the functions above loaded.
            _library: Library,
        }

        impl Api {
            fn load() -> Option<Api> {
                // Loading runs the initialisers of the library and of those
                // it needs, which are safe to run at any time.
                let library = Library::open(b"libldap.so.2").ok()?;
                // Each type above is the one the headers of OpenLDAP give the
                // function of that name.
                unsafe {
                    Some(Api {
                        $($name: library.get(stringify!($name))?,)*
                        ber_printf: library.get("ber_printf")?,
                        ber_scanf: library.get("ber_scanf")?,
                        _library: library,
                    })
                }
            }
        }
    };
}

functions! {
    ldap_initialize(*mut Ld, Text) -> c_int;
    ldap_destroy(Ld) -> c_int;
    ldap_is_ldap_url(Text) -> c_int;
    ldap_err2string(c_int) -> Text;
    ldap_set_option(Ld, c_int, *const c_void) -> c_int;
    ldap_get_option(Ld, c_int, *mut c_void) -> c_int;
    ldap_sasl_bind(Ld, Text, Text, *mut BerVal, Controls, Controls, *mut c_int) -> c_int;
    ldap_sasl_bind_s(Ld, Text, Text, *mut BerVal, Controls, Controls, *mut *mut BerVal) -> c_int;
    ldap_sasl_interactive_bind_s(Ld, Text, Text, Controls, Controls, c_uint, InteractProc, *mut c_void) -> c_int;
    ldap_result(Ld, c_int, c_int, *mut c_void, *mut Msg) -> c_int;
    ldap_msgfree(Msg) -> c_int;
    ldap_search_ext(Ld, Text, c_int, Text, *mut *mut c_char, c_int, Controls, Controls, *mut c_void, c_int, *mut c_int) -> c_int;
    ldap_search_ext_s(Ld, Text, c_int, Text, *mut *mut c_char, c_int, Controls, Controls, *mut c_void, c_int, *mut Msg) -> c_int;
    ldap_add_ext(Ld, Text, *mut *mut LdapMod, Controls, Controls, *mut c_int) -> c_int;
    ldap_add_ext_s(Ld, Text, *mut *mut LdapMod, Controls, Controls) -> c_int;
    ldap_modify_ext(Ld, Text, *mut *mut LdapMod, Controls, Controls, *mut c_int) -> c_int;
    ldap_modify_ext_s(Ld, Text, *mut *mut LdapMod, Controls, Controls) -> c_int;
    ldap_delete_ext(Ld, Text, Controls, Controls, *mut c_int) -> c_int;
    ldap_delete_ext_s(Ld, Text, Controls, Controls) -> c_int;
    ldap_compare_ext_s(Ld, Text, Text, *mut BerVal, Controls, Controls) -> c_int;
    ldap_rename(Ld, Text, Text, Text, c_int, Controls, Controls, *mut c_int) -> c_int;
    ldap_rename_s(Ld, Text, Text, Text, c_int, Controls, Controls) -> c_int;
    ldap_count_entries(Ld, Msg) -> c_int;
    ldap_first_entry(Ld, Msg) -> Msg;
    ldap_next_entry(Ld, Msg) -> Msg;
    ldap_count_references(Ld, Msg) -> c_int;
    ldap_first_reference(Ld, Msg) -> Msg;
    ldap_next_reference(Ld, Msg) -> Msg;
    ldap_first_attribute(Ld, Msg, *mut Ber) -> *mut c_char;
    ldap_next_attribute(Ld, Msg, Ber) -> *mut c_char;
    ldap_get_values_len(Ld, Msg, Text) -> *mut *mut BerVal;
    ldap_value_free_len(*mut *mut BerVal);
    ldap_get_dn(Ld, Msg) -> *mut c_char;
    ldap_explode_dn(Text, c_int) -> *mut *mut c_char;
    ldap_dn2ufn(Text) -> *mut c_char;
    ldap_memfree(*mut c_void);
    ldap_memvfree(*mut *mut c_void);
    ldap_parse_result(Ld, Msg, *mut c_int, *mut *mut c_char, *mut *mut c_char, *mut *mut *mut c_char, *mut Controls, c_int) -> c_int;
    ldap_parse_extended_result(Ld, Msg, *mut *mut c_char, *mut *mut BerVal, c_int) -> c_int;
    ldap_parse_reference(Ld, Msg, *mut *mut *mut c_char, *mut Controls, c_int) -> c_int;
    ldap_set_rebind_proc(Ld, Option<RebindProc>, *mut c_void) -> c_int;
    ldap_start_tls_s(Ld, Controls, Controls) -> c_int;
    ldap_extended_operation(Ld, Text, *mut BerVal, Controls, Controls, *mut c_int) -> c_int;
    ldap_extended_operation_s(Ld, Text, *mut BerVal, Controls, Controls, *mut *mut c_char, *mut *mut BerVal) -> c_int;
    ldap_passwd(Ld, *mut BerVal, *mut BerVal, *mut BerVal, Controls, Controls, *mut c_int) -> c_int;
    ldap_parse_passwd(Ld, Msg, *mut BerVal) -> c_int;
    ldap_whoami_s(Ld, *mut *mut BerVal, Controls, Controls) -> c_int;
    ldap_refresh_s(Ld, *mut BerVal, c_int, *mut c_int, Controls, Controls) -> c_int;
    ldap_control_free(*mut LdapControl);
    ldap_controls_free(Controls);
    ldap_create_page_control_value(Ld, c_int, *mut BerVal, *mut BerVal) -> c_int;
    ldap_parse_pageresponse_control(Ld, *mut LdapControl, *mut c_int, *mut BerVal) -> c_int;
    ldap_create_assertion_control_value(Ld, *mut c_char, *mut BerVal) -> c_int;
    ldap_put_vrFilter(Ber, Text) -> c_int;
    ldap_create_sort_control_value(Ld, *mut *mut SortKey, *mut BerVal) -> c_int;
    ldap_parse_sortresponse_control(Ld, *mut LdapControl, *mut c_int, *mut *mut c_char) -> c_int;
    ldap_create_vlv_control_value(Ld, *mut VlvInfo, *mut BerVal) -> c_int;
    ldap_parse_vlvresponse_control(Ld, *mut LdapControl, *mut c_int, *mut c_int, *mut *mut BerVal, *mut c_int) -> c_int;
    ldap_create_passwordpolicy_control(Ld, *mut *mut LdapControl) -> c_int;
    ldap_parse_passwordpolicy_control(Ld, *mut LdapControl, *mut c_int, *mut c_int, *mut c_int) -> c_int;
    ber_alloc_t(c_int) -> Ber;
    ber_init(*mut BerVal) -> Ber;
    ber_free(Ber, c_int);
    ber_flatten2(Ber, *mut BerVal, c_int) -> c_int;
    ber_memfree(*mut c_void);
    ber_bvfree(*mut BerVal);
    ber_bvarray_free(*mut BerVal);
}

/// The library, or nothing on a system without it.
pub fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(Api::load).as_ref()
}
