//! `phpcredits()` and the credits `phpinfo()` ends with.
//
// A close port of `ext/standard/credits.c` in php-src 8.6, with the lists of
// `credits_sapi.h` and `credits_ext.h`, Copyright (c) The PHP Group and
// Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md). Authors:
// Rasmus Lerdorf and Zeev Suraski.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

const GROUP: i64 = 1;
const GENERAL: i64 = 2;
const SAPI: i64 = 4;
const MODULES: i64 = 8;
const DOCS: i64 = 16;
pub(super) const FULLPAGE: i64 = 32;
const QA: i64 = 64;
const WEB: i64 = 128;
pub(super) const ALL: i64 = 0xFFFF_FFFF;

const GROUP_MEMBERS: &str = "Thies C. Arntzen, Stig Bakken, Shane Caraveo, Andi Gutmans, Rasmus Lerdorf, Sam Ruby, Sascha Schumann, Zeev Suraski, Jim Winstead, Andrei Zmievski";
const DESIGNERS: &str = "Andi Gutmans, Rasmus Lerdorf, Zeev Suraski, Marcus Boerger";
const QA_TEAM: &str = "Ilia Alshanetsky, Joerg Behrens, Antony Dovgal, Stefan Esser, Moriyoshi Koizumi, Magnus Maatta, Sebastian Nohn, Derick Rethans, Melvyn Sopacua, Pierre-Alain Joye, Dmitry Stogov, Felipe Pena, David Soria Parra, Stanislav Malyshev, Julien Pauli, Stephen Zarkos, Anatol Belski, Remi Collet, Ferenc Kovacs";

const AUTHORS: &[(&str, &str)] = &[
    ("Zend Scripting Language Engine", "Andi Gutmans, Zeev Suraski, Stanislav Malyshev, Marcus Boerger, Dmitry Stogov, Xinchen Hui, Nikita Popov"),
    ("Extension Module API", "Andi Gutmans, Zeev Suraski, Andrei Zmievski"),
    ("UNIX Build and Modularization", "Stig Bakken, Sascha Schumann, Jani Taskinen, Peter Kokot"),
    ("Windows Support", "Shane Caraveo, Zeev Suraski, Wez Furlong, Pierre-Alain Joye, Anatol Belski, Kalle Sommer Nielsen"),
    ("Server API (SAPI) Abstraction Layer", "Andi Gutmans, Shane Caraveo, Zeev Suraski"),
    ("Streams Abstraction Layer", "Wez Furlong, Sara Golemon"),
    ("PHP Data Objects Layer", "Wez Furlong, Marcus Boerger, Sterling Hughes, George Schlossnagle, Ilia Alshanetsky"),
    ("Output Handler", "Zeev Suraski, Thies C. Arntzen, Marcus Boerger, Michael Wallner"),
    ("Consistent 64 bit support", "Anthony Ferrara, Anatol Belski"),
];

const SAPI_MODULES: &[(&str, &str)] = &[
    ("Apache 2 Handler", "Ian Holsman, Justin Erenkrantz (based on Apache 2 Filter code)"),
    ("CGI / FastCGI", "Rasmus Lerdorf, Stig Bakken, Shane Caraveo, Dmitry Stogov"),
    ("CLI", "Edin Kadribasic, Marcus Boerger, Johannes Schlueter, Moriyoshi Koizumi, Xinchen Hui"),
    ("Embed", "Edin Kadribasic"),
    ("FastCGI Process Manager", "Andrei Nigmatulin, dreamcat4, Antony Dovgal, Jerome Loyet"),
    ("litespeed", "George Wang"),
    ("phpdbg", "Felipe Pena, Joe Watkins, Bob Weinand"),
];

const EXTENSIONS: &[(&str, &str)] = &[
    ("BC Math", "Andi Gutmans"),
    ("Bzip2", "Sterling Hughes"),
    ("Calendar", "Shane Caraveo, Colin Viebrock, Hartmut Holzgraefe, Wez Furlong"),
    ("COM and .Net", "Wez Furlong"),
    ("ctype", "Hartmut Holzgraefe"),
    ("cURL", "Sterling Hughes"),
    ("Date/Time Support", "Derick Rethans"),
    ("DB-LIB (MS SQL, Sybase)", "Wez Furlong, Frank M. Kromann, Adam Baratz"),
    ("DBA", "Sascha Schumann, Marcus Boerger"),
    ("DOM", "Christian Stocker, Rob Richards, Marcus Boerger, Nora Dossche"),
    ("enchant", "Pierre-Alain Joye, Ilia Alshanetsky"),
    ("EXIF", "Rasmus Lerdorf, Marcus Boerger"),
    ("FFI", "Dmitry Stogov"),
    ("fileinfo", "Ilia Alshanetsky, Pierre Alain Joye, Scott MacVicar, Derick Rethans, Anatol Belski"),
    ("Firebird driver for PDO", "Ard Biesheuvel"),
    ("FTP", "Stefan Esser, Andrew Skalski"),
    ("GD imaging", "Rasmus Lerdorf, Stig Bakken, Jim Winstead, Jouni Ahto, Ilia Alshanetsky, Pierre-Alain Joye, Marcus Boerger, Mark Randall"),
    ("GetText", "Alex Plotnick"),
    ("GNU GMP support", "Stanislav Malyshev"),
    ("Iconv", "Rui Hirokawa, Stig Bakken, Moriyoshi Koizumi"),
    ("Input Filter", "Rasmus Lerdorf, Derick Rethans, Pierre-Alain Joye, Ilia Alshanetsky"),
    ("Internationalization", "Ed Batutis, Vladimir Iordanov, Dmitry Lakhtyuk, Stanislav Malyshev, Vadim Savchuk, Kirti Velankar"),
    ("JSON", "Jakub Zelenka, Omar Kilani, Scott MacVicar"),
    ("LDAP", "Amitay Isaacs, Eric Warnke, Rasmus Lerdorf, Gerrit Thomson, Stig Venaas"),
    ("LIBXML", "Christian Stocker, Rob Richards, Marcus Boerger, Wez Furlong, Shane Caraveo"),
    ("Multibyte String Functions", "Tsukada Takuya, Rui Hirokawa"),
    ("MySQL driver for PDO", "George Schlossnagle, Wez Furlong, Ilia Alshanetsky, Johannes Schlueter"),
    ("MySQLi", "Zak Greant, Georg Richter, Andrey Hristov, Ulf Wendel"),
    ("MySQLnd", "Andrey Hristov, Ulf Wendel, Georg Richter, Johannes Schlüter"),
    ("ODBC driver for PDO", "Wez Furlong"),
    ("ODBC", "Stig Bakken, Andreas Karajannis, Frank M. Kromann, Daniel R. Kalowsky"),
    ("Opcache", "Andi Gutmans, Zeev Suraski, Stanislav Malyshev, Dmitry Stogov, Xinchen Hui"),
    ("OpenSSL", "Stig Venaas, Wez Furlong, Sascha Kettler, Scott MacVicar, Eliot Lear"),
    ("pcntl", "Jason Greene, Arnaud Le Blanc"),
    ("Perl Compatible Regexps", "Andrei Zmievski"),
    ("PHP Archive", "Gregory Beaver, Marcus Boerger"),
    ("PHP Data Objects", "Wez Furlong, Marcus Boerger, Sterling Hughes, George Schlossnagle, Ilia Alshanetsky"),
    ("PHP hash", "Sara Golemon, Rasmus Lerdorf, Stefan Esser, Michael Wallner, Scott MacVicar"),
    ("Posix", "Kristian Koehntopp"),
    ("PostgreSQL driver for PDO", "Edin Kadribasic, Ilia Alshanetsky"),
    ("PostgreSQL", "Jouni Ahto, Zeev Suraski, Yasuo Ohgaki, Chris Kings-Lynne"),
    ("random", "Go Kudo, Tim Düsterhus, Guilliam Xavier, Christoph M. Becker, Jakub Zelenka, Bob Weinand, Máté Kocsis, and Original RNG implementators"),
    ("Readline", "Thies C. Arntzen"),
    ("Reflection", "Marcus Boerger, Timm Friebe, George Schlossnagle, Andrei Zmievski, Johannes Schlueter"),
    ("Sessions", "Sascha Schumann, Andrei Zmievski"),
    ("Shared Memory Operations", "Slava Poliakov, Ilia Alshanetsky"),
    ("SimpleXML", "Sterling Hughes, Marcus Boerger, Rob Richards"),
    ("SNMP", "Rasmus Lerdorf, Harrie Hazewinkel, Mike Jackson, Steven Lawrance, Johann Hanne, Boris Lytochkin"),
    ("SOAP", "Brad Lafountain, Shane Caraveo, Dmitry Stogov"),
    ("Sockets", "Chris Vandomelen, Sterling Hughes, Daniel Beulshausen, Jason Greene"),
    ("Sodium", "Frank Denis"),
    ("SPL", "Marcus Boerger, Etienne Kneuss"),
    ("SQLite 3.x driver for PDO", "Wez Furlong"),
    ("SQLite3", "Scott MacVicar, Ilia Alshanetsky, Brad Dewar"),
    ("System V Message based IPC", "Wez Furlong"),
    ("System V Semaphores", "Tom May"),
    ("System V Shared Memory", "Christian Cartus"),
    ("tidy", "John Coggeshall, Ilia Alshanetsky"),
    ("tokenizer", "Andrei Zmievski, Johannes Schlueter"),
    ("uri", "Máté Kocsis, Tim Düsterhus, Ignace Nyamagana Butera, Arnaud Le Blanc, Dennis Snell, Nora Dossche, Nicolas Grekas"),
    ("XML", "Stig Bakken, Thies C. Arntzen, Sterling Hughes"),
    ("XMLReader", "Rob Richards"),
    ("XMLWriter", "Rob Richards, Pierre-Alain Joye"),
    ("XSL", "Christian Stocker, Rob Richards"),
    ("Zip", "Pierre-Alain Joye, Remi Collet"),
    ("Zlib", "Rasmus Lerdorf, Stefan Roehrich, Zeev Suraski, Jade Nicoletti, Michael Wallner"),
];

const DOCUMENTATION: &[(&str, &str)] = &[
    ("Authors", "Mehdi Achour, Friedhelm Betz, Antony Dovgal, Nuno Lopes, Hannes Magnusson, Philip Olson, Georg Richter, Damien Seguy, Jakub Vrana, Adam Harvey"),
    ("Editor", "Peter Cowburn"),
    ("User Note Maintainers", "Daniel P. Brown, Thiago Henrique Pojda"),
    ("Other Contributors", "Previously active authors, editors and other contributors are listed in the manual."),
];

const WEBSITES: &[(&str, &str)] = &[
    ("PHP Websites Team", "Rasmus Lerdorf, Hannes Magnusson, Philip Olson, Lukas Kahwe Smith, Pierre-Alain Joye, Kalle Sommer Nielsen, Peter Cowburn, Adam Harvey, Ferenc Kovacs, Levi Morrison"),
    ("Event Maintainers", "Damien Seguy, Daniel P. Brown"),
    ("Network Infrastructure", "Daniel P. Brown"),
    ("Windows Infrastructure", "Alex Schoenmaker"),
];

pub fn register(table: &mut Table) {
    table.add("phpcredits", phpcredits);
}

fn phpcredits(interp: &Interp, args: &mut Args) -> Result<Value> {
    let flags = args.int_or(0, ALL);
    interp.echo(credits(flags, interp.sapi.is_web()).as_bytes())?;
    Ok(Value::Bool(true))
}

/// The tables as `phpinfo()` lays them out, in text or in HTML.
struct Page {
    html: bool,
    text: String,
}

impl Page {
    fn start(&mut self) {
        self.text.push_str(if self.html { "<table>\n" } else { "\n" });
    }

    fn end(&mut self) {
        if self.html {
            self.text.push_str("</table>\n");
        }
    }

    /// A heading across the table; in text, centred in a line of 74.
    fn title(&mut self, columns: usize, title: &str) {
        if self.html {
            let title = title.replace('&', "&amp;");
            self.text.push_str(&format!("<tr class=\"h\"><th colspan=\"{columns}\">{title}</th></tr>\n"));
        } else {
            let half = (74usize.saturating_sub(title.len()) / 2).max(1);
            self.text.push_str(&format!("{:half$}{title}{:half$}\n", "", ""));
        }
    }

    fn heading(&mut self, first: &str, second: &str) {
        match self.html {
            true => self.text.push_str(&format!("<tr class=\"h\"><th>{first}</th><th>{second}</th></tr>\n")),
            false => self.text.push_str(&format!("{first} => {second}\n")),
        }
    }

    fn row(&mut self, cells: &[&str]) {
        if !self.html {
            self.text.push_str(&cells.join(" => "));
            self.text.push('\n');
            return;
        }
        self.text.push_str("<tr>");
        for (column, cell) in cells.iter().enumerate() {
            let class = if column == 0 { "e" } else { "v" };
            let cell = cell.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            self.text.push_str(&format!("<td class=\"{class}\">{cell} </td>"));
        }
        self.text.push_str("</tr>\n");
    }

    fn one(&mut self, title: &str, members: &str) {
        self.start();
        self.title(1, title);
        self.row(&[members]);
        self.end();
    }

    fn two(&mut self, title: &str, heading: Option<&str>, lines: &[(&str, &str)]) {
        self.start();
        self.title(2, title);
        if let Some(heading) = heading {
            self.heading(heading, "Authors");
        }
        for (what, who) in lines {
            self.row(&[what, who]);
        }
        self.end();
    }
}

/// `php_print_credits`.
pub(super) fn credits(flags: i64, html: bool) -> String {
    let full = html && flags & FULLPAGE != 0;
    let mut page = Page { html, text: String::new() };
    if full {
        page.text.push_str(
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"DTD/xhtml1-transitional.dtd\">\n\
             <html xmlns=\"http://www.w3.org/1999/xhtml\"><head>\n<title>PHP 8.6.1 - phpcredits()</title>\
             <meta name=\"ROBOTS\" content=\"NOINDEX,NOFOLLOW,NOARCHIVE\" /></head>\n<body><div class=\"center\">\n",
        );
    }
    page.text.push_str(if html { "<h1>PHP Credits</h1>\n" } else { "PHP Credits\n" });
    if flags & GROUP != 0 {
        page.one("PHP Group", GROUP_MEMBERS);
    }
    if flags & GENERAL != 0 {
        page.one("Language Design & Concept", DESIGNERS);
        page.two("PHP Authors", Some("Contribution"), AUTHORS);
    }
    if flags & SAPI != 0 {
        page.two("SAPI Modules", Some("Contribution"), SAPI_MODULES);
    }
    if flags & MODULES != 0 {
        page.two("Module Authors", Some("Module"), EXTENSIONS);
    }
    if flags & DOCS != 0 {
        page.two("PHP Documentation", None, DOCUMENTATION);
    }
    if flags & QA != 0 {
        page.one("PHP Quality Assurance Team", QA_TEAM);
    }
    if flags & WEB != 0 {
        page.two("Websites and Infrastructure team", None, WEBSITES);
    }
    if full {
        page.text.push_str("</div></body></html>\n");
    }
    page.text
}
