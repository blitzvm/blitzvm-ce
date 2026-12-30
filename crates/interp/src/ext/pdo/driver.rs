//! What a database driver provides to PDO.

use crate::control::Unwind;
use crate::interp::Interp;
use blitz_runtime::{Array, Cell, Value};
use std::any::Any;

pub const PARAM_NULL: i64 = 0;
pub const PARAM_INT: i64 = 1;
pub const PARAM_STR: i64 = 2;
pub const PARAM_LOB: i64 = 3;
pub const PARAM_STR_CHAR: i64 = 0x2000_0000;
pub const PARAM_STR_NATL: i64 = 0x4000_0000;
pub const PARAM_STMT: i64 = 4;
pub const PARAM_BOOL: i64 = 5;

/// Why a driver call did not work.
pub enum Fail {
    /// The database refused: its SQLSTATE. The driver keeps the details.
    Driver(String),
    /// An error PDO words itself: SQLSTATE and detail.
    Pdo(&'static str, String),
    /// An exception is already on its way.
    Raised(Unwind),
    /// Nothing more to say.
    Quiet,
}

impl From<Unwind> for Fail {
    fn from(unwind: Unwind) -> Fail {
        Fail::Raised(unwind)
    }
}

pub type Op<T> = std::result::Result<T, Fail>;

/// A bound parameter or column.
#[derive(Clone)]
pub struct Param {
    /// The position from 0, or -1 while only the name is known.
    pub number: i64,
    /// With its leading colon for a parameter.
    pub name: Option<Vec<u8>>,
    /// The bound variable; a copy of the value for `bindValue`.
    pub value: Cell,
    pub kind: i64,
    /// The length `bindParam` gave for a value coming back, or 0.
    pub max_length: i64,
    /// Kept while the binding lasts, as PHP does; no driver here reads it.
    pub driver_options: Value,
}

impl Param {
    /// The type without the flags added to it.
    pub fn base_kind(&self) -> i64 {
        self.kind & 0x1fff_ffff
    }
}

/// What is known about a column of the result.
#[derive(Clone)]
pub struct Column {
    pub name: Vec<u8>,
}

/// One open database.
pub trait Connection {
    /// Whether a persistent connection can still be used.
    fn is_alive(&self) -> bool {
        true
    }
    /// The last `PDO` object of a persistent connection is gone: rolls back an
    /// open transaction and does what the driver does between requests
    /// (`pdo_dbh_free_storage`, the driver's `persistent_shutdown`). There is
    /// nobody to report a failure to, and no PHP function is called.
    fn release(&self);
    fn prepare(&self, interp: &Interp, sql: &[u8], options: Option<&Array>) -> Op<Box<dyn Statement>>;
    /// Runs statements that give no rows; the number of rows changed.
    fn exec(&self, interp: &Interp, sql: &[u8]) -> Op<i64>;
    /// `error_mode` says how to report what the driver refuses itself.
    fn quote(&self, interp: &Interp, text: &[u8], kind: i64, error_mode: i64) -> Op<Vec<u8>>;
    fn begin(&self, interp: &Interp) -> Op<()>;
    fn commit(&self, interp: &Interp) -> Op<()>;
    fn roll_back(&self, interp: &Interp) -> Op<()>;
    fn in_transaction(&self) -> bool;
    /// False for an attribute the driver does not take.
    fn set_attribute(&self, interp: &Interp, attribute: i64, value: &Value) -> Op<bool>;
    /// None for an attribute the driver does not know.
    fn attribute(&self, interp: &Interp, attribute: i64) -> Op<Option<Value>>;
    fn last_insert_id(&self, interp: &Interp, name: Option<&[u8]>) -> Op<Vec<u8>>;
    /// The driver's own code and message for the last error.
    fn error_info(&self) -> Option<(i64, Vec<u8>)>;
    /// What the driver adds to `errorInfo()` after its code and message.
    fn error_extra(&self) -> Vec<Value> {
        Vec::new()
    }
    /// For the methods only one driver has.
    fn as_any(&self) -> &dyn Any;
}

/// One prepared statement. The methods take `&self` because a PHP function
/// called while the statement runs can use it again.
pub trait Statement {
    /// Looks at a parameter as it is bound, before it is kept.
    fn register(&self, _interp: &Interp, _param: &mut Param) -> Op<()> {
        Ok(())
    }

    /// Gives a bound parameter to the database before execution.
    fn bind(&self, interp: &Interp, param: &mut Param) -> Op<()>;
    fn execute(&self, interp: &Interp) -> Op<()>;
    /// The text sent to the database, if the driver fills the values in
    /// itself.
    fn sent_query(&self) -> Option<Vec<u8>> {
        None
    }
    /// Goes to the next row; false after the last.
    fn fetch(&self, interp: &Interp, orientation: i64, offset: i64) -> Op<bool>;
    fn column_count(&self) -> usize;
    fn column_name(&self, index: usize) -> Vec<u8>;
    /// The value of a column of the current row.
    fn column(&self, interp: &Interp, index: usize) -> Op<Value>;
    /// The value of a column bound as `PARAM_LOB`, if it is more than what
    /// `column` gives.
    fn large_column(&self, _interp: &Interp, _index: usize) -> Op<Option<Value>> {
        Ok(None)
    }

    /// The rows the last execution changed.
    fn row_count(&self) -> i64;
    /// What `getColumnMeta` adds for a column; None if there is nothing to tell.
    /// The declared length (-1 if unknown) and precision of a column.
    fn column_size(&self, _index: usize) -> (i64, i64) {
        (-1, 0)
    }

    fn column_meta(&self, interp: &Interp, index: usize) -> Op<Option<Array>>;
    /// Whether `column_meta` answers for a statement that has not run; PDO
    /// then refuses the column, which it knows nothing of yet.
    fn has_meta_before_execute(&self) -> bool {
        false
    }
    fn attribute(&self, interp: &Interp, attribute: i64) -> Op<Option<Value>>;
    fn set_attribute(&self, interp: &Interp, attribute: i64, value: &Value) -> Op<bool>;
    /// Goes to the next result, None if the driver has only one.
    fn next_rowset(&self, interp: &Interp) -> Op<Option<bool>>;
    fn close_cursor(&self, interp: &Interp) -> Op<()>;
}
