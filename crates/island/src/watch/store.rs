//! Windows' own record of notifications, a database it writes milliseconds after one is sent.
//! Asking WinRT takes a third of a second and makes Windows rewrite all of it. This only reads,
//! with the SQLite that comes with Windows. The tables aren't documented, so anything unexpected
//! means `None`, and the caller asks WinRT instead. What's read is never written down anywhere.

use std::ffi::c_void;
use std::path::Path;

pub struct Row {
    pub id: u32,
    pub xml: String,
    /// What Windows can start the sender by.
    pub app_id: String,
    /// When it came, as `ticks_now` counts.
    pub made: i64,
    /// For texts in `xml` that are only a name.
    pub values: Vec<(String, String)>,
}

windows_core::link!("winsqlite3.dll" "system" fn sqlite3_open_v2(name: *const u8, database: *mut *mut c_void, flags: i32, vfs: *const u8) -> i32);
windows_core::link!("winsqlite3.dll" "system" fn sqlite3_close(database: *mut c_void) -> i32);
windows_core::link!("winsqlite3.dll" "system" fn sqlite3_busy_timeout(database: *mut c_void, milliseconds: i32) -> i32);
windows_core::link!("winsqlite3.dll" "system" fn sqlite3_prepare_v2(database: *mut c_void, sql: *const u8, bytes: i32, statement: *mut *mut c_void, rest: *mut *const u8) -> i32);
windows_core::link!("winsqlite3.dll" "system" fn sqlite3_bind_int64(statement: *mut c_void, at: i32, value: i64) -> i32);
windows_core::link!("winsqlite3.dll" "system" fn sqlite3_step(statement: *mut c_void) -> i32);
windows_core::link!("winsqlite3.dll" "system" fn sqlite3_column_int64(statement: *mut c_void, column: i32) -> i64);
windows_core::link!("winsqlite3.dll" "system" fn sqlite3_column_blob(statement: *mut c_void, column: i32) -> *const u8);
windows_core::link!("winsqlite3.dll" "system" fn sqlite3_column_bytes(statement: *mut c_void, column: i32) -> i32);
windows_core::link!("winsqlite3.dll" "system" fn sqlite3_finalize(statement: *mut c_void) -> i32);

const OK: i32 = 0;
const ROW: i32 = 100;
const DONE: i32 = 101;

struct Database(*mut c_void);

impl Drop for Database {
    fn drop(&mut self) {
        // SAFETY: from `open`, closed only here, after its statements, which borrow it.
        unsafe { sqlite3_close(self.0) };
    }
}

struct Statement<'a>(*mut c_void, std::marker::PhantomData<&'a Database>);

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        // SAFETY: from `prepare`, and freed only here.
        unsafe { sqlite3_finalize(self.0) };
    }
}

impl Database {
    fn open(file: &Path) -> Option<Self> {
        const READ_ONLY: i32 = 1;
        let name = format!("{}\0", file.to_str()?);
        let mut database = Self(std::ptr::null_mut());
        // SAFETY: the name ends in a nul and both outlive the call. It's closed even if this fails.
        let opened = unsafe { sqlite3_open_v2(name.as_ptr(), &mut database.0, READ_ONLY, std::ptr::null()) };
        if opened != OK {
            return None;
        }
        // SAFETY: it's open.
        unsafe { sqlite3_busy_timeout(database.0, 50) };
        Some(database)
    }

    /// `number` is the `?1` in `sql`, if it has one.
    fn prepare(&self, sql: &str, number: Option<i64>) -> Option<Statement<'_>> {
        let mut statement = Statement(std::ptr::null_mut(), std::marker::PhantomData);
        // SAFETY: the database is open, and `sql` is as long as it says.
        let ready = unsafe { sqlite3_prepare_v2(self.0, sql.as_ptr(), sql.len() as i32, &mut statement.0, std::ptr::null_mut()) };
        if ready != OK {
            return None;
        }
        if let Some(number) = number {
            // SAFETY: just prepared.
            if unsafe { sqlite3_bind_int64(statement.0, 1, number) } != OK {
                return None;
            }
        }
        Some(statement)
    }
}

impl Statement<'_> {
    /// Whether there's another row, or `None` if it can't be read.
    fn step(&mut self) -> Option<bool> {
        // SAFETY: prepared, and not yet freed.
        match unsafe { sqlite3_step(self.0) } {
            ROW => Some(true),
            DONE => Some(false),
            _ => None,
        }
    }

    // The two below are only for after `step` found a row.
    fn number(&self, column: i32) -> i64 {
        // SAFETY: on a row, with a column the query asks for.
        unsafe { sqlite3_column_int64(self.0, column) }
    }

    fn text(&self, column: i32) -> String {
        // SAFETY: as above. The bytes stay until the next step, and are copied before.
        unsafe {
            let from = sqlite3_column_blob(self.0, column);
            let length = sqlite3_column_bytes(self.0, column);
            if from.is_null() || length <= 0 {
                return String::new();
            }
            String::from_utf8_lossy(std::slice::from_raw_parts(from, length as usize)).into_owned()
        }
    }
}

fn open() -> Option<Database> {
    let home = std::env::var_os("LOCALAPPDATA")?;
    Database::open(&Path::new(&home).join(r"Microsoft\Windows\Notifications\wpndatabase.db"))
}

/// The toasts with a number above `last`, in order.
pub fn newer_than(last: i64) -> Option<Vec<Row>> {
    rows(&open()?, last)
}

fn rows(database: &Database, last: i64) -> Option<Vec<Row>> {
    // Anything longer than 64 KB is no message.
    let mut toasts = database.prepare(
        "SELECT n.Id, n.Payload, h.PrimaryId, n.ArrivalTime FROM Notification n \
         JOIN NotificationHandler h ON h.RecordId = n.HandlerId \
         WHERE n.Type = 'toast' AND n.Id > ?1 AND length(n.Payload) <= 65536 ORDER BY n.Id",
        Some(last),
    )?;
    let mut rows = vec![];
    while toasts.step()? {
        let Ok(id) = u32::try_from(toasts.number(0)) else { continue };
        let xml = toasts.text(1);
        let mut values = vec![];
        // Only some have texts to fill in, and an older Windows may not have the table.
        if xml.contains('{')
            && let Some(mut data) = database.prepare("SELECT Key, Value FROM NotificationData WHERE NotificationId = ?1", Some(id.into()))
        {
            while data.step() == Some(true) && values.len() < 64 {
                values.push((data.text(0), data.text(1)));
            }
        }
        rows.push(Row { id, xml, app_id: toasts.text(2), made: toasts.number(3), values });
    }
    Some(rows)
}

/// The highest number so far, of any kind of notification, or 0 without any.
pub fn newest() -> Option<u32> {
    let database = open()?;
    let mut most = database.prepare("SELECT max(Id) FROM Notification", None)?;
    most.step()?.then(|| u32::try_from(most.number(0)).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up one, laid out as Windows does it.
    #[test]
    fn reads_toasts_after_a_number() {
        windows_core::link!("winsqlite3.dll" "system" fn sqlite3_exec(database: *mut c_void, sql: *const u8, row: *const c_void, to: *const c_void, error: *const c_void) -> i32);
        let file = std::env::temp_dir().join(format!("islet-store-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let name = format!("{}\0", file.to_str().unwrap());
        let mut made = Database(std::ptr::null_mut());
        let sql = "CREATE TABLE NotificationHandler (RecordId INTEGER PRIMARY KEY, PrimaryId TEXT);
            CREATE TABLE Notification (Id INTEGER, HandlerId INTEGER, Type TEXT, Payload BLOB, ArrivalTime INT64);
            CREATE TABLE NotificationData (NotificationId INTEGER, Key TEXT, Value TEXT);
            INSERT INTO NotificationHandler VALUES (1, 'An.App');
            INSERT INTO Notification VALUES (3, 1, 'toast', CAST('<a>{b}</a>' AS BLOB), 9), (2, 1, 'toast', 'old', 8),
                (4, 1, 'badge', 'no', 9), (5, 1, 'toast', zeroblob(70000), 9);
            INSERT INTO NotificationData VALUES (3, 'b', 'c');\0";
        // SAFETY: both strings end in a nul, and no callback is given.
        unsafe {
            assert_eq!(sqlite3_open_v2(name.as_ptr(), &mut made.0, 6, std::ptr::null()), OK);
            assert_eq!(sqlite3_exec(made.0, sql.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null()), OK);
        }
        drop(made);
        let database = Database::open(&file).unwrap();
        let read = rows(&database, 2).unwrap();
        let [row] = &read[..] else { panic!("{} rows", read.len()) };
        assert_eq!((row.id, row.xml.as_str(), row.app_id.as_str(), row.made), (3, "<a>{b}</a>", "An.App", 9));
        assert_eq!(row.values, [("b".to_string(), "c".to_string())]);
        assert!(database.prepare("SELECT Nothing FROM Notification", None).is_none());
        drop(database);
        std::fs::remove_file(file).unwrap();
    }
}
