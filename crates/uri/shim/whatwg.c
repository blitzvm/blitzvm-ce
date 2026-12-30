/*
 * What Rust needs of lexbor's URL parser, so that no C structure is declared in
 * Rust. Every URL has a memory pool of its own.
 *
 * The way lexbor is called follows ext/uri/uri_parser_whatwg.c of php-src
 * (BSD-3-Clause, Máté Kocsis; see THIRD_PARTY_NOTICES.md).
 */
#include <stdlib.h>
#include <string.h>
#include "lexbor/url/url.h"

typedef struct {
	lexbor_mraw_t mraw;
	lxb_url_t *url;
} blitz_url;

typedef struct {
	const lxb_char_t *data;
	size_t length;
} blitz_text;

typedef struct {
	blitz_text scheme, username, password, path, query, fragment;
	int host_kind; /* lxb_url_host_type_t */
	int has_port;
	unsigned port;
	int opaque_path;
	int special;
	int file;
} blitz_url_parts;

typedef lxb_status_t (*blitz_sink)(const lxb_char_t *data, size_t length, void *context);

/* A pool without a URL yet. */
blitz_url *blitz_url_new(void)
{
	blitz_url *handle = calloc(1, sizeof(*handle));
	if (handle != NULL && lexbor_mraw_init(&handle->mraw, 1024) != LXB_STATUS_OK) {
		free(handle);
		return NULL;
	}
	return handle;
}

void blitz_url_free(blitz_url *handle)
{
	lexbor_mraw_destroy(&handle->mraw, false);
	free(handle);
}

/* A URL with nothing in it, as a start for setting components. */
int blitz_url_make_empty(blitz_url *handle, int unknown_scheme)
{
	handle->url = lexbor_mraw_calloc(&handle->mraw, sizeof(lxb_url_t));
	if (handle->url == NULL) {
		return 0;
	}
	handle->url->mraw = &handle->mraw;
	if (unknown_scheme) {
		handle->url->scheme.type = LXB_URL_SCHEMEL_TYPE__UNKNOWN;
	}
	return 1;
}

int blitz_url_copy(blitz_url *target, const blitz_url *source)
{
	target->url = lxb_url_clone(&target->mraw, source->url);
	return target->url != NULL;
}

/* A parser that allocates in the pool of the URL it is used on. */
lxb_url_parser_t *blitz_url_parser_new(blitz_url *handle)
{
	lxb_url_parser_t *parser = calloc(1, sizeof(*parser));
	if (parser != NULL && lxb_url_parser_init(parser, &handle->mraw) != LXB_STATUS_OK) {
		free(parser);
		return NULL;
	}
	return parser;
}

void blitz_url_parser_free(lxb_url_parser_t *parser)
{
	lxb_url_parser_destroy(parser, true);
}

size_t blitz_url_error_count(const lxb_url_parser_t *parser)
{
	return parser->log == NULL ? 0 : lexbor_plog_length(parser->log);
}

/* The error's type, and the rest of the input from where it is. */
int blitz_url_error(const lxb_url_parser_t *parser, size_t index, const char **context)
{
	const lexbor_plog_entry_t *entry = lexbor_array_obj_get(&parser->log->list, index);
	*context = (const char *) entry->data;
	return (int) entry->id;
}

/* input ends with a zero that the length does not count. */
int blitz_url_parse(lxb_url_parser_t *parser, blitz_url *handle, const blitz_url *base, const lxb_char_t *input, size_t length)
{
	handle->url = lxb_url_parse(parser, base == NULL ? NULL : base->url, input, length);
	return handle->url != NULL;
}

/* Runs the basic URL parser from the state numbered here on an existing URL. */
int blitz_url_parse_from(lxb_url_parser_t *parser, blitz_url *handle, const blitz_url *base, const lxb_char_t *input, size_t length, int state)
{
	static const lxb_url_state_t states[] = {
		LXB_URL_STATE_NO_SCHEME_STATE,
		LXB_URL_STATE_PATH_START_STATE,
		LXB_URL_STATE_FILE_STATE,
		LXB_URL_STATE_OPAQUE_PATH_STATE,
	};
	return lxb_url_parse_basic(parser, handle->url, base == NULL ? NULL : base->url,
		input, length, states[state], LXB_ENCODING_UTF_8) == LXB_STATUS_OK;
}

int blitz_url_set(lxb_url_parser_t *parser, blitz_url *handle, int component, const lxb_char_t *data, size_t length)
{
	lxb_url_t *url = handle->url;
	lxb_status_t status;

	switch (component) {
		case 0: status = lxb_url_api_protocol_set(url, parser, data, length); break;
		case 1: status = lxb_url_api_username_set(url, data, length); break;
		case 2: status = lxb_url_api_password_set(url, data, length); break;
		case 3: status = lxb_url_api_hostname_set(url, parser, data, length); break;
		case 4: status = lxb_url_api_port_set(url, parser, data, length); break;
		case 5: status = lxb_url_api_pathname_set(url, parser, data, length); break;
		case 6: status = lxb_url_api_search_set(url, parser, data, length); break;
		default: status = lxb_url_api_hash_set(url, parser, data, length); break;
	}
	return status == LXB_STATUS_OK;
}

void blitz_url_remove_path(blitz_url *handle)
{
	lxb_url_path_set_null(handle->url);
}

void blitz_url_remove_query(blitz_url *handle)
{
	lxb_url_query_set_null(handle->url);
}

void blitz_url_remove_fragment(blitz_url *handle)
{
	lxb_url_fragment_set_null(handle->url);
}

static blitz_text text(const lexbor_str_t *str)
{
	blitz_text result = {str->data, str->length};
	return result;
}

void blitz_url_read(const blitz_url *handle, blitz_url_parts *parts)
{
	const lxb_url_t *url = handle->url;

	parts->scheme = text(&url->scheme.name);
	parts->username = text(&url->username);
	parts->password = text(&url->password);
	parts->path = text(&url->path.str);
	parts->query = text(&url->query);
	parts->fragment = text(&url->fragment);
	parts->host_kind = (int) url->host.type;
	parts->has_port = url->has_port;
	parts->port = url->port;
	parts->opaque_path = url->path.opaque;
	parts->special = lxb_url_is_special(url);
	parts->file = url->scheme.type == LXB_URL_SCHEMEL_TYPE_FILE;
}

/* The host as PHP gives it; a domain in Unicode when asked for. */
int blitz_url_host(const blitz_url *handle, int unicode, blitz_sink sink, void *context)
{
	const lxb_url_host_t *host = &handle->url->host;

	switch (host->type) {
		case LXB_URL_HOST_TYPE_IPV4:
			return lxb_url_serialize_host_ipv4(host->u.ipv4, sink, context) == LXB_STATUS_OK;
		case LXB_URL_HOST_TYPE_IPV6:
			sink((const lxb_char_t *) "[", 1, context);
			lxb_url_serialize_host_ipv6(host->u.ipv6, sink, context);
			sink((const lxb_char_t *) "]", 1, context);
			return 1;
		case LXB_URL_HOST_TYPE_EMPTY:
		case LXB_URL_HOST_TYPE__UNDEF:
			return 1;
		default:
			break;
	}
	if (unicode) {
		lxb_unicode_idna_t idna = {0};
		if (lxb_unicode_idna_init(&idna) != LXB_STATUS_OK) {
			return 0;
		}
		lxb_status_t status = lxb_url_serialize_host_unicode(&idna, host, sink, context);
		lxb_unicode_idna_destroy(&idna, false);
		return status == LXB_STATUS_OK;
	}
	return sink(host->u.domain.data, host->u.domain.length, context) == LXB_STATUS_OK;
}

int blitz_url_write(const blitz_url *handle, int unicode, int exclude_fragment, blitz_sink sink, void *context)
{
	if (unicode) {
		lxb_unicode_idna_t idna = {0};
		if (lxb_unicode_idna_init(&idna) != LXB_STATUS_OK) {
			return 0;
		}
		lxb_status_t status = lxb_url_serialize_idna(&idna, handle->url, sink, context, exclude_fragment);
		lxb_unicode_idna_destroy(&idna, false);
		return status == LXB_STATUS_OK;
	}
	return lxb_url_serialize(handle->url, sink, context, exclude_fragment) == LXB_STATUS_OK;
}

int blitz_url_ipv6(lxb_url_parser_t *parser, const lxb_char_t *data, size_t length)
{
	uint16_t pieces[8];
	return lxb_url_parse_host_ipv6(parser, data, length, pieces) == LXB_STATUS_OK;
}

/* Percent-encodes by one of the URL Standard's sets; % is always encoded. */
int blitz_url_percent_encode(const lxb_char_t *data, size_t length, int set, blitz_sink sink, void *context)
{
	static const lxb_url_map_type_t maps[] = {
		LXB_URL_MAP_USERINFO,
		LXB_URL_MAP_C0,
		LXB_URL_MAP_PATH,
		LXB_URL_MAP_PATH, /* a segment of a path, where / is encoded too */
		LXB_URL_MAP_QUERY,
		LXB_URL_MAP_SPECIAL_QUERY,
		LXB_URL_MAP_X_WWW_FORM,
		LXB_URL_MAP_FRAGMENT,
	};
	uint8_t map[256];
	lexbor_mraw_t mraw = {0};
	lexbor_str_t result = {0};

	memcpy(map, lxb_url_get_percent_encoding_map(), sizeof(map));
	map['%'] = 0xff;
	if (set == 3) {
		map['/'] |= LXB_URL_MAP_PATH;
	}
	if (lexbor_mraw_init(&mraw, 1024) != LXB_STATUS_OK) {
		return 0;
	}
	lxb_status_t status = lxb_url_percent_encode_utf_8(data, length, &result, &mraw, map, maps[set], set == 6);
	if (status == LXB_STATUS_OK && result.length > 0) {
		sink(result.data, result.length, context);
	}
	lexbor_mraw_destroy(&mraw, false);
	return status == LXB_STATUS_OK;
}
