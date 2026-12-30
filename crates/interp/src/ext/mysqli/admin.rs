//! Server administration, statistics and queries whose answer is read later.
//
// A close port of `ext/mysqli` of php-src 8.6, Copyright (c) The PHP Group and
// Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md). Authors:
// Zak Greant, Georg Richter, Andrey Hristov, Ulf Wendel.

use super::{connected, failed, link_of, open_link, outdated, succeeded, take_head, target};
use crate::builtin::{Args, Handler, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

/// The statistics mysqlnd keeps. None are collected here, as with
/// `mysqlnd.collect_statistics` off: each is reported as zero.
const STATISTICS: &str = "bytes_sent bytes_received packets_sent packets_received protocol_overhead_in protocol_overhead_out bytes_received_ok_packet bytes_received_eof_packet bytes_received_rset_header_packet bytes_received_rset_field_meta_packet bytes_received_rset_row_packet bytes_received_prepare_response_packet bytes_received_change_user_packet packets_sent_command packets_received_ok packets_received_eof packets_received_rset_header packets_received_rset_field_meta packets_received_rset_row packets_received_prepare_response packets_received_change_user result_set_queries non_result_set_queries no_index_used bad_index_used slow_queries buffered_sets unbuffered_sets ps_buffered_sets ps_unbuffered_sets flushed_normal_sets flushed_ps_sets ps_prepared_never_executed ps_prepared_once_executed rows_fetched_from_server_normal rows_fetched_from_server_ps rows_buffered_from_client_normal rows_buffered_from_client_ps rows_fetched_from_client_normal_buffered rows_fetched_from_client_normal_unbuffered rows_fetched_from_client_ps_buffered rows_fetched_from_client_ps_unbuffered rows_fetched_from_client_ps_cursor rows_affected_normal rows_affected_ps rows_skipped_normal rows_skipped_ps copy_on_write_saved copy_on_write_performed command_buffer_too_small connect_success connect_failure connection_reused reconnect pconnect_success active_connections active_persistent_connections explicit_close implicit_close disconnect_close in_middle_of_command_close explicit_free_result implicit_free_result explicit_stmt_close implicit_stmt_close mem_emalloc_count mem_emalloc_amount mem_ecalloc_count mem_ecalloc_amount mem_erealloc_count mem_erealloc_amount mem_efree_count mem_efree_amount mem_malloc_count mem_malloc_amount mem_calloc_count mem_calloc_amount mem_realloc_count mem_realloc_amount mem_free_count mem_free_amount mem_estrndup_count mem_strndup_count mem_estrdup_count mem_strdup_count mem_edupl_count mem_dupl_count proto_text_fetched_null proto_text_fetched_bit proto_text_fetched_tinyint proto_text_fetched_short proto_text_fetched_int24 proto_text_fetched_int proto_text_fetched_bigint proto_text_fetched_decimal proto_text_fetched_float proto_text_fetched_double proto_text_fetched_date proto_text_fetched_year proto_text_fetched_time proto_text_fetched_datetime proto_text_fetched_timestamp proto_text_fetched_string proto_text_fetched_blob proto_text_fetched_enum proto_text_fetched_set proto_text_fetched_geometry proto_text_fetched_other proto_binary_fetched_null proto_binary_fetched_bit proto_binary_fetched_tinyint proto_binary_fetched_short proto_binary_fetched_int24 proto_binary_fetched_int proto_binary_fetched_bigint proto_binary_fetched_decimal proto_binary_fetched_float proto_binary_fetched_double proto_binary_fetched_date proto_binary_fetched_year proto_binary_fetched_time proto_binary_fetched_datetime proto_binary_fetched_timestamp proto_binary_fetched_string proto_binary_fetched_json proto_binary_fetched_blob proto_binary_fetched_enum proto_binary_fetched_set proto_binary_fetched_geometry proto_binary_fetched_other init_command_executed_count init_command_failed_count com_quit com_init_db com_query com_field_list com_create_db com_drop_db com_refresh com_shutdown com_statistics com_process_info com_connect com_process_kill com_debug com_ping com_time com_delayed_insert com_change_user com_binlog_dump com_table_dump com_connect_out com_register_slave com_stmt_prepare com_stmt_execute com_stmt_send_long_data com_stmt_close com_stmt_reset com_stmt_set_option com_stmt_fetch com_deamon bytes_received_real_data_normal bytes_received_real_data_ps";

fn statistics() -> Value {
    let mut all = Array::new();
    for name in STATISTICS.split(' ') {
        all.set_str(name, Value::from("0"));
    }
    Value::array(all)
}

fn client_stats(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(statistics())
}

fn connection_stats(interp: &Interp, args: &mut Args) -> Result<Value> {
    open_link(interp, args)?;
    Ok(statistics())
}

/// There are no persistent links.
fn links_stats(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let mut all = Array::new();
    all.set_str("total", Value::Int(super::open_links(interp)));
    for name in ["active_plinks", "cached_plinks"] {
        all.set_str(name, Value::Int(0));
    }
    Ok(Value::array(all))
}

/// `mysqli_debug` needs a debug build of the client; without one it does
/// nothing.
fn debug(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(true))
}

fn dump_debug_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, _, client) = open_link(interp, args)?;
    let answer = client.borrow_mut().dump_debug_info();
    match answer {
        Ok(()) => {
            succeeded(interp, &object);
            Ok(Value::Bool(true))
        }
        Err(error) => failed(interp, &object, &args.function.name, &error),
    }
}

fn refresh(interp: &Interp, args: &mut Args) -> Result<Value> {
    outdated(interp, args, "refresh", "8.4, use FLUSH SQL statement instead")?;
    let (_, first) = target(interp, args, "mysqli")?;
    let options = args.int(first) as u8;
    let (object, _, _, client) = open_link(interp, args)?;
    let answer = client.borrow_mut().refresh(options);
    match answer {
        Ok(()) => {
            succeeded(interp, &object);
            Ok(Value::Bool(true))
        }
        Err(error) => failed(interp, &object, &args.function.name, &error),
    }
}

/// `mysqli_query` with `MYSQLI_ASYNC`: the statement is sent and its answer
/// left for `reap_async_query`.
pub(super) fn send_only(interp: &Interp, args: &Args, sql: &[u8], buffered: bool) -> Result<Value> {
    let (object, _, link, client) = open_link(interp, args)?;
    let sent = client.borrow_mut().send_query(sql);
    match sent {
        Ok(()) => {
            link.0.borrow_mut().pending = Some(buffered);
            Ok(Value::Bool(true))
        }
        Err(error) => failed(interp, &object, &args.function.name, &error),
    }
}

fn reap_async_query(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, link, client) = open_link(interp, args)?;
    let pending = link.0.borrow_mut().pending.take();
    let Some(buffered) = pending else {
        return Ok(Value::Bool(false));
    };
    let reply = client.borrow_mut().open_next_result();
    match reply {
        Ok(head) => {
            take_head(&link, head);
            super::refresh(interp, &object);
            super::answer(interp, &object, &args.function.name, buffered)
        }
        Err(error) => failed(interp, &object, &args.function.name, &error),
    }
}

/// Every link with a statement under way counts as ready: reading its answer
/// waits for it.
fn poll(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = |index: usize| match args.get(index) {
        Value::Array(list) => Some(list),
        _ => None,
    };
    let (read, error) = (list(0), list(1));
    if read.is_none() && error.is_none() {
        return Err(interp.value_error("No stream arrays were passed"));
    }
    if args.int(3) < 0 {
        return Err(interp.value_error("mysqli_poll(): Argument #4 ($seconds) must be greater than or equal to 0"));
    }
    if args.len() > 4 && args.int(4) < 0 {
        return Err(interp.value_error("mysqli_poll(): Argument #5 ($microseconds) must be greater than or equal to 0"));
    }
    // Of the links to read, those with an answer under way are ready and the
    // others rejected.
    let (mut ready, mut idle) = (Array::new(), Array::new());
    let mut watched = 0;
    for (list, reading) in [(&read, true), (&error, false)] {
        for value in list.iter().flat_map(|list| list.values()) {
            let Value::Object(object) = &value else { continue };
            connected(interp, object)?;
            if !reading {
                watched += 1;
            } else if link_of(object).0.borrow().pending.is_some() {
                ready.push(value.clone());
            } else {
                idle.push(value.clone());
            }
        }
    }
    let count = ready.len() as i64;
    let failed = (ready.is_empty() && watched == 0).then(|| match idle.is_empty() {
        true => "No stream arrays were passed",
        false => "All arrays passed are clear",
    });
    let lists = [(read.is_some(), ready), (error.is_some(), Array::new()), (true, idle)];
    for (index, (passed, list)) in lists.into_iter().enumerate() {
        if passed {
            let old = args.cell(index).replace(Value::array(list));
            drop(old);
        }
    }
    match failed {
        Some(message) => {
            interp.warning(format!("{}(): {message}", args.function.name))?;
            Ok(Value::Bool(false))
        }
        None => Ok(Value::Int(count)),
    }
}

/// The operations that are a method of `mysqli` and a function.
pub(super) const ADMIN: &[(&str, &str, Handler)] = &[
    ("debug", "mysqli_debug", debug),
    ("dump_debug_info", "mysqli_dump_debug_info", dump_debug_info),
    ("get_connection_stats", "mysqli_get_connection_stats", connection_stats),
    ("reap_async_query", "mysqli_reap_async_query", reap_async_query),
    ("refresh", "mysqli_refresh", refresh),
];

pub(super) fn register(table: &mut Table) {
    for &(_, function, handler) in ADMIN {
        table.add(function, handler);
    }
    table.add("mysqli_get_client_stats", client_stats);
    table.add("mysqli_get_links_stats", links_stats);
    table.add("mysqli_poll", poll);
}

pub(super) fn methods(add: &mut impl FnMut(String, Handler)) {
    for &(method, _, handler) in ADMIN {
        add(format!("mysqli::{method}"), handler);
    }
    add("mysqli::poll".into(), poll);
}
