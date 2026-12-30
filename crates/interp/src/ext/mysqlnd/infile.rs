//! `LOAD DATA LOCAL INFILE`: the server asks for a file and the client sends
//! it, if its settings let it. The rules follow php-src
//! ext/mysqlnd/mysqlnd_loaddata.c (BSD-3-Clause, The PHP Group and
//! Contributors).

use super::{server_error, Answer, Client, Error, Head};
use crate::ext::standard::file::basedir;
use std::io::Read;

/// The most one packet of a file holds.
const CHUNK: usize = 4092;

/// Which files a connection may send.
#[derive(Default)]
pub struct Infile {
    /// Any file (`MYSQLI_OPT_LOCAL_INFILE`).
    pub enabled: bool,
    /// Else only what is under this directory.
    pub directory: Option<Vec<u8>>,
    /// `open_basedir`, which holds for either.
    pub basedir: Option<basedir::Later>,
}

impl Infile {
    fn open(&self, name: &[u8]) -> Result<std::fs::File, Error> {
        let forbidden = |message: &str| Err(Error::client(2068, message));
        if !self.enabled && self.directory.is_none() {
            return forbidden(
                "LOAD DATA LOCAL INFILE is forbidden, check related settings like \
                 mysqli.allow_local_infile|mysqli.local_infile_directory or \
                 Pdo\\Mysql::ATTR_LOCAL_INFILE|Pdo\\Mysql::ATTR_LOCAL_INFILE_DIRECTORY",
            );
        }
        if let Some(directory) = &self.directory {
            if !std::fs::metadata(basedir::expand(directory)).is_ok_and(|found| found.is_dir()) {
                return forbidden("cannot open local_infile_directory");
            }
            if !self.enabled && !basedir::within(directory, name) {
                return forbidden("LOAD DATA LOCAL INFILE DIRECTORY restriction in effect. Unable to open file");
            }
        }
        let opened = match &self.basedir {
            Some(basedir) => basedir.read(name),
            None => std::fs::File::open(basedir::expand(name)),
        };
        opened.map_err(|error| match error.kind() {
            std::io::ErrorKind::PermissionDenied if error.raw_os_error() == Some(1) => {
                Error::client(2000, "open_basedir restriction in effect. Unable to open file")
            }
            _ => {
                let shown = &name[..name.len().min(64)];
                Error::client(7890, [b"Can't find file '".as_slice(), shown, b"'."].concat())
            }
        })
    }
}

impl Client {
    /// Answers the server's request for a file.
    pub(super) fn send_file(&mut self, name: &[u8]) -> Result<Head, Error> {
        let mut trouble = None;
        match self.infile.open(name) {
            Ok(mut file) => {
                let mut chunk = [0; CHUNK];
                loop {
                    match file.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(count) => self.write(&chunk[..count])?,
                        Err(_) => {
                            trouble = Some(Error::client(2000, "Error reading file"));
                            break;
                        }
                    }
                }
            }
            Err(error) => trouble = Some(error),
        }
        // An empty packet ends the file, or stands for none.
        self.write(&[])?;
        let answer = self.read()?;
        if answer.first() != Some(&0) {
            return Err(server_error(&answer));
        }
        let answer = Answer::read(&answer).ok_or_else(Error::malformed)?;
        let affected = self.take(&answer);
        match trouble {
            Some(error) => Err(error),
            None => Ok(Head::Ok { affected }),
        }
    }
}
