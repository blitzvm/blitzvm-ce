/* libxslt reports through a printf-like function, which Rust cannot define:
 * this one formats the text and hands it on. */
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>

void blitz_xslt_report(const char *text);

void xsltSetGenericErrorFunc(void *context, void (*handler)(void *, const char *, ...));

static void format(void *context, const char *message, ...)
{
	va_list arguments;
	int length;
	char *text;

	(void) context;
	va_start(arguments, message);
	length = vsnprintf(NULL, 0, message, arguments);
	va_end(arguments);
	if (length < 0 || (text = malloc((size_t) length + 1)) == NULL) {
		return;
	}
	va_start(arguments, message);
	vsnprintf(text, (size_t) length + 1, message, arguments);
	va_end(arguments);
	blitz_xslt_report(text);
	free(text);
}

void blitz_xslt_catch_errors(void)
{
	xsltSetGenericErrorFunc(NULL, format);
}
