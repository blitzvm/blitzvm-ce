/*
 * What Rust needs of uriparser, so that no C structure is declared in Rust.
 *
 * The way uriparser is called follows ext/uri/uri_parser_rfc3986.c of php-src
 * (BSD-3-Clause, Máté Kocsis; see THIRD_PARTY_NOTICES.md).
 */
#include <stdlib.h>
#include <string.h>
#include <uriparser/Uri.h>

/* A part of a URI; data is NULL when the part is absent. */
typedef struct {
	const char *data;
	size_t length;
} blitz_range;

typedef struct {
	blitz_range scheme, userinfo, host, port, query, fragment;
	int host_kind; /* 0 none, 1 IPv4, 2 IPv6, 3 IPvFuture, 4 registered name */
	int absolute_path;
} blitz_uri_parts;

static blitz_range range(const UriTextRangeA *text)
{
	blitz_range result = {NULL, 0};
	if (text->first != NULL && text->afterLast != NULL) {
		result.data = text->first;
		result.length = (size_t) (text->afterLast - text->first);
	}
	return result;
}

/* A URI with nothing in it. */
UriUriA *blitz_uri_new(void)
{
	return calloc(1, sizeof(UriUriA));
}

void blitz_uri_free(UriUriA *uri)
{
	uriFreeUriMembersA(uri);
	free(uri);
}

/* The result owns its text, so the input may go. */
int blitz_uri_parse(UriUriA *uri, const char *first, size_t length)
{
	int result = uriParseSingleUriExA(uri, first, first + length, NULL);
	if (result != URI_SUCCESS) {
		return result;
	}
	return uriMakeOwnerA(uri);
}

int blitz_uri_resolve(UriUriA *target, const UriUriA *reference, const UriUriA *base)
{
	int result = uriAddBaseUriExA(target, reference, base, URI_RESOLVE_STRICTLY);
	if (result != URI_SUCCESS) {
		return result;
	}
	return uriMakeOwnerA(target);
}

int blitz_uri_copy(UriUriA *target, const UriUriA *source)
{
	return uriCopyUriA(target, source);
}

int blitz_uri_normalize(UriUriA *uri)
{
	unsigned int mask = 0;
	int result = uriNormalizeSyntaxMaskRequiredExA(uri, &mask);
	if (result != URI_SUCCESS || mask == URI_NORMALIZED) {
		return result;
	}
	return uriNormalizeSyntaxExA(uri, mask);
}

void blitz_uri_read(const UriUriA *uri, blitz_uri_parts *parts)
{
	parts->scheme = range(&uri->scheme);
	parts->userinfo = range(&uri->userInfo);
	parts->host = range(&uri->hostText);
	parts->port = range(&uri->portText);
	parts->query = range(&uri->query);
	parts->fragment = range(&uri->fragment);
	parts->absolute_path = uri->absolutePath;

	if (parts->host.data == NULL) {
		parts->host_kind = 0;
	} else if (uri->hostData.ip4 != NULL) {
		parts->host_kind = 1;
	} else if (uri->hostData.ip6 != NULL) {
		parts->host_kind = 2;
	} else if (uri->hostData.ipFuture.first != NULL) {
		parts->host_kind = 3;
	} else {
		parts->host_kind = 4;
	}
}

/* Writes the path to out, when given, and returns its length. */
size_t blitz_uri_path(const UriUriA *uri, char *out)
{
	size_t length = 0;
	int leading_slash = uri->absolutePath || (uri->pathHead != NULL && uriHasHostA(uri));

	if (leading_slash) {
		if (out != NULL) {
			out[length] = '/';
		}
		length++;
	}
	for (const UriPathSegmentA *segment = uri->pathHead; segment != NULL; segment = segment->next) {
		size_t size = (size_t) (segment->text.afterLast - segment->text.first);
		if (out != NULL) {
			memcpy(out + length, segment->text.first, size);
		}
		length += size;
		if (segment->next != NULL) {
			if (out != NULL) {
				out[length] = '/';
			}
			length++;
		}
	}
	return length;
}

/* The length of the URI written out, or -1. */
int blitz_uri_length(const UriUriA *uri)
{
	int length = 0;
	if (uriToStringCharsRequiredA(uri, &length) != URI_SUCCESS) {
		return -1;
	}
	return length;
}

/* out has room for the length and a terminating zero. */
int blitz_uri_write(const UriUriA *uri, char *out, int length)
{
	return uriToStringA(out, uri, length + 1, NULL);
}

/* Sets a component; a NULL first removes it. */
int blitz_uri_set(UriUriA *uri, int component, const char *first, size_t length)
{
	const char *last = first == NULL ? NULL : first + length;
	switch (component) {
		case 0: return uriSetSchemeA(uri, first, last);
		case 1: return uriSetUserInfoA(uri, first, last);
		case 2: return uriSetHostAutoA(uri, first, last);
		case 3: return uriSetPortTextA(uri, first, last);
		case 4: return uriSetPathA(uri, first, last);
		case 5: return uriSetQueryA(uri, first, last);
		default: return uriSetFragmentA(uri, first, last);
	}
}

/* Whether the text is well formed as the component blitz_uri_set numbers. */
int blitz_uri_well_formed(int component, const char *first, size_t length)
{
	const char *last = first + length;
	switch (component) {
		case 0: return uriIsWellFormedSchemeA(first, last) == URI_TRUE;
		case 1: return uriIsWellFormedUserInfoA(first, last) == URI_TRUE;
		case 2:
			if (length == 0) {
				return 1;
			}
			if (first[0] == '[') {
				if (last[-1] != ']') {
					return 0;
				}
				if (length >= 2 && (first[1] == 'v' || first[1] == 'V')) {
					return uriIsWellFormedHostIpFutureA(first + 1, last - 1) == URI_SUCCESS;
				}
				return uriIsWellFormedHostIp6A(first + 1, last - 1) == URI_SUCCESS;
			}
			return uriIsWellFormedHostIp4A(first, last) == URI_TRUE
				|| uriIsWellFormedHostRegNameA(first, last) == URI_TRUE;
		case 3: return uriIsWellFormedPortA(first, last) == URI_TRUE;
		case 4: return uriIsWellFormedPathA(first, last, URI_FALSE) == URI_TRUE;
		case 5: return uriIsWellFormedQueryA(first, last) == URI_TRUE;
		default: return uriIsWellFormedFragmentA(first, last) == URI_TRUE;
	}
}
