//! The web server of `blitz-core serve`, and the CGI way of taking a request.
//!
//! - `options`: the command line of `serve`;
//! - `processes`: one process per worker, started again if it dies;
//! - `handover`: the settings a worker is given out of sight;
//! - `listen`: connections and requests, and who answers them;
//! - `http`: reading a request;
//! - `respond`: writing a response and the log;
//! - `files`: which file a path names, and static files;
//! - `cli_server`, `classic`, `worker`: the three ways to serve;
//! - `cgi`: one request from the environment and standard input.

mod cgi;
mod classic;
mod cli_server;
mod files;
mod handover;
mod http;
mod listen;
mod mime;
mod options;
mod processes;
mod respond;
mod status;
mod worker;

pub use cgi::cgi;
pub use processes::serve;
