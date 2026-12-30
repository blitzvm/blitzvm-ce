//! The token numbers of PHP 8.6 and the words and signs that have one.

pub const T_LNUMBER: i64 = 260;
pub const T_DNUMBER: i64 = 261;
pub const T_STRING: i64 = 262;
pub const T_NAME_FULLY_QUALIFIED: i64 = 263;
pub const T_NAME_RELATIVE: i64 = 264;
pub const T_NAME_QUALIFIED: i64 = 265;
pub const T_VARIABLE: i64 = 266;
pub const T_INLINE_HTML: i64 = 267;
pub const T_ENCAPSED_AND_WHITESPACE: i64 = 268;
pub const T_CONSTANT_ENCAPSED_STRING: i64 = 269;
pub const T_STRING_VARNAME: i64 = 270;
pub const T_NUM_STRING: i64 = 271;
pub const T_INCLUDE: i64 = 272;
pub const T_INCLUDE_ONCE: i64 = 273;
pub const T_EVAL: i64 = 274;
pub const T_REQUIRE: i64 = 275;
pub const T_REQUIRE_ONCE: i64 = 276;
pub const T_LOGICAL_OR: i64 = 277;
pub const T_LOGICAL_XOR: i64 = 278;
pub const T_LOGICAL_AND: i64 = 279;
pub const T_PRINT: i64 = 280;
pub const T_YIELD: i64 = 281;
pub const T_YIELD_FROM: i64 = 282;
pub const T_INSTANCEOF: i64 = 283;
pub const T_NEW: i64 = 284;
pub const T_CLONE: i64 = 285;
pub const T_EXIT: i64 = 286;
pub const T_IF: i64 = 287;
pub const T_ELSEIF: i64 = 288;
pub const T_ELSE: i64 = 289;
pub const T_ENDIF: i64 = 290;
pub const T_ECHO: i64 = 291;
pub const T_DO: i64 = 292;
pub const T_WHILE: i64 = 293;
pub const T_ENDWHILE: i64 = 294;
pub const T_FOR: i64 = 295;
pub const T_ENDFOR: i64 = 296;
pub const T_FOREACH: i64 = 297;
pub const T_ENDFOREACH: i64 = 298;
pub const T_DECLARE: i64 = 299;
pub const T_ENDDECLARE: i64 = 300;
pub const T_AS: i64 = 301;
pub const T_SWITCH: i64 = 302;
pub const T_ENDSWITCH: i64 = 303;
pub const T_CASE: i64 = 304;
pub const T_DEFAULT: i64 = 305;
pub const T_MATCH: i64 = 306;
pub const T_BREAK: i64 = 307;
pub const T_CONTINUE: i64 = 308;
pub const T_GOTO: i64 = 309;
pub const T_FUNCTION: i64 = 310;
pub const T_FN: i64 = 311;
pub const T_CONST: i64 = 312;
pub const T_RETURN: i64 = 313;
pub const T_TRY: i64 = 314;
pub const T_CATCH: i64 = 315;
pub const T_FINALLY: i64 = 316;
pub const T_THROW: i64 = 317;
pub const T_USE: i64 = 318;
pub const T_INSTEADOF: i64 = 319;
pub const T_GLOBAL: i64 = 320;
pub const T_STATIC: i64 = 321;
pub const T_ABSTRACT: i64 = 322;
pub const T_FINAL: i64 = 323;
pub const T_PRIVATE: i64 = 324;
pub const T_PROTECTED: i64 = 325;
pub const T_PUBLIC: i64 = 326;
pub const T_PRIVATE_SET: i64 = 327;
pub const T_PROTECTED_SET: i64 = 328;
pub const T_PUBLIC_SET: i64 = 329;
pub const T_READONLY: i64 = 330;
pub const T_VAR: i64 = 331;
pub const T_UNSET: i64 = 332;
pub const T_ISSET: i64 = 333;
pub const T_EMPTY: i64 = 334;
pub const T_HALT_COMPILER: i64 = 335;
pub const T_CLASS: i64 = 336;
pub const T_TRAIT: i64 = 337;
pub const T_INTERFACE: i64 = 338;
pub const T_ENUM: i64 = 339;
pub const T_EXTENDS: i64 = 340;
pub const T_IMPLEMENTS: i64 = 341;
pub const T_NAMESPACE: i64 = 342;
pub const T_LIST: i64 = 343;
pub const T_ARRAY: i64 = 344;
pub const T_CALLABLE: i64 = 345;
pub const T_LINE: i64 = 346;
pub const T_FILE: i64 = 347;
pub const T_DIR: i64 = 348;
pub const T_CLASS_C: i64 = 349;
pub const T_TRAIT_C: i64 = 350;
pub const T_METHOD_C: i64 = 351;
pub const T_FUNC_C: i64 = 352;
pub const T_PROPERTY_C: i64 = 353;
pub const T_NS_C: i64 = 354;
pub const T_ATTRIBUTE: i64 = 355;
pub const T_PLUS_EQUAL: i64 = 356;
pub const T_MINUS_EQUAL: i64 = 357;
pub const T_MUL_EQUAL: i64 = 358;
pub const T_DIV_EQUAL: i64 = 359;
pub const T_CONCAT_EQUAL: i64 = 360;
pub const T_MOD_EQUAL: i64 = 361;
pub const T_AND_EQUAL: i64 = 362;
pub const T_OR_EQUAL: i64 = 363;
pub const T_XOR_EQUAL: i64 = 364;
pub const T_SL_EQUAL: i64 = 365;
pub const T_SR_EQUAL: i64 = 366;
pub const T_COALESCE_EQUAL: i64 = 367;
pub const T_BOOLEAN_OR: i64 = 368;
pub const T_BOOLEAN_AND: i64 = 369;
pub const T_IS_EQUAL: i64 = 370;
pub const T_IS_NOT_EQUAL: i64 = 371;
pub const T_IS_IDENTICAL: i64 = 372;
pub const T_IS_NOT_IDENTICAL: i64 = 373;
pub const T_IS_SMALLER_OR_EQUAL: i64 = 374;
pub const T_IS_GREATER_OR_EQUAL: i64 = 375;
pub const T_SPACESHIP: i64 = 376;
pub const T_SL: i64 = 377;
pub const T_SR: i64 = 378;
pub const T_INC: i64 = 379;
pub const T_DEC: i64 = 380;
pub const T_INT_CAST: i64 = 381;
pub const T_DOUBLE_CAST: i64 = 382;
pub const T_STRING_CAST: i64 = 383;
pub const T_ARRAY_CAST: i64 = 384;
pub const T_OBJECT_CAST: i64 = 385;
pub const T_BOOL_CAST: i64 = 386;
pub const T_UNSET_CAST: i64 = 387;
pub const T_VOID_CAST: i64 = 388;
pub const T_OBJECT_OPERATOR: i64 = 389;
pub const T_NULLSAFE_OBJECT_OPERATOR: i64 = 390;
pub const T_DOUBLE_ARROW: i64 = 391;
pub const T_COMMENT: i64 = 392;
pub const T_DOC_COMMENT: i64 = 393;
pub const T_OPEN_TAG: i64 = 394;
pub const T_OPEN_TAG_WITH_ECHO: i64 = 395;
pub const T_CLOSE_TAG: i64 = 396;
pub const T_WHITESPACE: i64 = 397;
pub const T_START_HEREDOC: i64 = 398;
pub const T_END_HEREDOC: i64 = 399;
pub const T_DOLLAR_OPEN_CURLY_BRACES: i64 = 400;
pub const T_CURLY_OPEN: i64 = 401;
pub const T_NS_SEPARATOR: i64 = 403;
pub const T_ELLIPSIS: i64 = 404;
pub const T_COALESCE: i64 = 405;
pub const T_POW: i64 = 406;
pub const T_POW_EQUAL: i64 = 407;
pub const T_PIPE: i64 = 408;
pub const T_AMPERSAND_FOLLOWED_BY_VAR_OR_VARARG: i64 = 409;
pub const T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG: i64 = 410;
pub const T_BAD_CHARACTER: i64 = 411;
pub const T_DOUBLE_COLON: i64 = 402;

/// `token_name`; of two names for a number, the first.
pub fn name(id: i64) -> Option<&'static str> {
    Some(match id {
        T_LNUMBER => "T_LNUMBER",
        T_DNUMBER => "T_DNUMBER",
        T_STRING => "T_STRING",
        T_NAME_FULLY_QUALIFIED => "T_NAME_FULLY_QUALIFIED",
        T_NAME_RELATIVE => "T_NAME_RELATIVE",
        T_NAME_QUALIFIED => "T_NAME_QUALIFIED",
        T_VARIABLE => "T_VARIABLE",
        T_INLINE_HTML => "T_INLINE_HTML",
        T_ENCAPSED_AND_WHITESPACE => "T_ENCAPSED_AND_WHITESPACE",
        T_CONSTANT_ENCAPSED_STRING => "T_CONSTANT_ENCAPSED_STRING",
        T_STRING_VARNAME => "T_STRING_VARNAME",
        T_NUM_STRING => "T_NUM_STRING",
        T_INCLUDE => "T_INCLUDE",
        T_INCLUDE_ONCE => "T_INCLUDE_ONCE",
        T_EVAL => "T_EVAL",
        T_REQUIRE => "T_REQUIRE",
        T_REQUIRE_ONCE => "T_REQUIRE_ONCE",
        T_LOGICAL_OR => "T_LOGICAL_OR",
        T_LOGICAL_XOR => "T_LOGICAL_XOR",
        T_LOGICAL_AND => "T_LOGICAL_AND",
        T_PRINT => "T_PRINT",
        T_YIELD => "T_YIELD",
        T_YIELD_FROM => "T_YIELD_FROM",
        T_INSTANCEOF => "T_INSTANCEOF",
        T_NEW => "T_NEW",
        T_CLONE => "T_CLONE",
        T_EXIT => "T_EXIT",
        T_IF => "T_IF",
        T_ELSEIF => "T_ELSEIF",
        T_ELSE => "T_ELSE",
        T_ENDIF => "T_ENDIF",
        T_ECHO => "T_ECHO",
        T_DO => "T_DO",
        T_WHILE => "T_WHILE",
        T_ENDWHILE => "T_ENDWHILE",
        T_FOR => "T_FOR",
        T_ENDFOR => "T_ENDFOR",
        T_FOREACH => "T_FOREACH",
        T_ENDFOREACH => "T_ENDFOREACH",
        T_DECLARE => "T_DECLARE",
        T_ENDDECLARE => "T_ENDDECLARE",
        T_AS => "T_AS",
        T_SWITCH => "T_SWITCH",
        T_ENDSWITCH => "T_ENDSWITCH",
        T_CASE => "T_CASE",
        T_DEFAULT => "T_DEFAULT",
        T_MATCH => "T_MATCH",
        T_BREAK => "T_BREAK",
        T_CONTINUE => "T_CONTINUE",
        T_GOTO => "T_GOTO",
        T_FUNCTION => "T_FUNCTION",
        T_FN => "T_FN",
        T_CONST => "T_CONST",
        T_RETURN => "T_RETURN",
        T_TRY => "T_TRY",
        T_CATCH => "T_CATCH",
        T_FINALLY => "T_FINALLY",
        T_THROW => "T_THROW",
        T_USE => "T_USE",
        T_INSTEADOF => "T_INSTEADOF",
        T_GLOBAL => "T_GLOBAL",
        T_STATIC => "T_STATIC",
        T_ABSTRACT => "T_ABSTRACT",
        T_FINAL => "T_FINAL",
        T_PRIVATE => "T_PRIVATE",
        T_PROTECTED => "T_PROTECTED",
        T_PUBLIC => "T_PUBLIC",
        T_PRIVATE_SET => "T_PRIVATE_SET",
        T_PROTECTED_SET => "T_PROTECTED_SET",
        T_PUBLIC_SET => "T_PUBLIC_SET",
        T_READONLY => "T_READONLY",
        T_VAR => "T_VAR",
        T_UNSET => "T_UNSET",
        T_ISSET => "T_ISSET",
        T_EMPTY => "T_EMPTY",
        T_HALT_COMPILER => "T_HALT_COMPILER",
        T_CLASS => "T_CLASS",
        T_TRAIT => "T_TRAIT",
        T_INTERFACE => "T_INTERFACE",
        T_ENUM => "T_ENUM",
        T_EXTENDS => "T_EXTENDS",
        T_IMPLEMENTS => "T_IMPLEMENTS",
        T_NAMESPACE => "T_NAMESPACE",
        T_LIST => "T_LIST",
        T_ARRAY => "T_ARRAY",
        T_CALLABLE => "T_CALLABLE",
        T_LINE => "T_LINE",
        T_FILE => "T_FILE",
        T_DIR => "T_DIR",
        T_CLASS_C => "T_CLASS_C",
        T_TRAIT_C => "T_TRAIT_C",
        T_METHOD_C => "T_METHOD_C",
        T_FUNC_C => "T_FUNC_C",
        T_PROPERTY_C => "T_PROPERTY_C",
        T_NS_C => "T_NS_C",
        T_ATTRIBUTE => "T_ATTRIBUTE",
        T_PLUS_EQUAL => "T_PLUS_EQUAL",
        T_MINUS_EQUAL => "T_MINUS_EQUAL",
        T_MUL_EQUAL => "T_MUL_EQUAL",
        T_DIV_EQUAL => "T_DIV_EQUAL",
        T_CONCAT_EQUAL => "T_CONCAT_EQUAL",
        T_MOD_EQUAL => "T_MOD_EQUAL",
        T_AND_EQUAL => "T_AND_EQUAL",
        T_OR_EQUAL => "T_OR_EQUAL",
        T_XOR_EQUAL => "T_XOR_EQUAL",
        T_SL_EQUAL => "T_SL_EQUAL",
        T_SR_EQUAL => "T_SR_EQUAL",
        T_COALESCE_EQUAL => "T_COALESCE_EQUAL",
        T_BOOLEAN_OR => "T_BOOLEAN_OR",
        T_BOOLEAN_AND => "T_BOOLEAN_AND",
        T_IS_EQUAL => "T_IS_EQUAL",
        T_IS_NOT_EQUAL => "T_IS_NOT_EQUAL",
        T_IS_IDENTICAL => "T_IS_IDENTICAL",
        T_IS_NOT_IDENTICAL => "T_IS_NOT_IDENTICAL",
        T_IS_SMALLER_OR_EQUAL => "T_IS_SMALLER_OR_EQUAL",
        T_IS_GREATER_OR_EQUAL => "T_IS_GREATER_OR_EQUAL",
        T_SPACESHIP => "T_SPACESHIP",
        T_SL => "T_SL",
        T_SR => "T_SR",
        T_INC => "T_INC",
        T_DEC => "T_DEC",
        T_INT_CAST => "T_INT_CAST",
        T_DOUBLE_CAST => "T_DOUBLE_CAST",
        T_STRING_CAST => "T_STRING_CAST",
        T_ARRAY_CAST => "T_ARRAY_CAST",
        T_OBJECT_CAST => "T_OBJECT_CAST",
        T_BOOL_CAST => "T_BOOL_CAST",
        T_UNSET_CAST => "T_UNSET_CAST",
        T_VOID_CAST => "T_VOID_CAST",
        T_OBJECT_OPERATOR => "T_OBJECT_OPERATOR",
        T_NULLSAFE_OBJECT_OPERATOR => "T_NULLSAFE_OBJECT_OPERATOR",
        T_DOUBLE_ARROW => "T_DOUBLE_ARROW",
        T_COMMENT => "T_COMMENT",
        T_DOC_COMMENT => "T_DOC_COMMENT",
        T_OPEN_TAG => "T_OPEN_TAG",
        T_OPEN_TAG_WITH_ECHO => "T_OPEN_TAG_WITH_ECHO",
        T_CLOSE_TAG => "T_CLOSE_TAG",
        T_WHITESPACE => "T_WHITESPACE",
        T_START_HEREDOC => "T_START_HEREDOC",
        T_END_HEREDOC => "T_END_HEREDOC",
        T_DOLLAR_OPEN_CURLY_BRACES => "T_DOLLAR_OPEN_CURLY_BRACES",
        T_CURLY_OPEN => "T_CURLY_OPEN",
        T_DOUBLE_COLON => "T_DOUBLE_COLON",
        T_NS_SEPARATOR => "T_NS_SEPARATOR",
        T_ELLIPSIS => "T_ELLIPSIS",
        T_COALESCE => "T_COALESCE",
        T_POW => "T_POW",
        T_POW_EQUAL => "T_POW_EQUAL",
        T_PIPE => "T_PIPE",
        T_AMPERSAND_FOLLOWED_BY_VAR_OR_VARARG => "T_AMPERSAND_FOLLOWED_BY_VAR_OR_VARARG",
        T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG => "T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG",
        T_BAD_CHARACTER => "T_BAD_CHARACTER",
        _ => return None,
    })
}

/// Words, in whatever case they are written.
pub const KEYWORDS: &[(&[u8], i64)] = &[
    (b"exit", T_EXIT),
    (b"die", T_EXIT),
    (b"fn", T_FN),
    (b"function", T_FUNCTION),
    (b"const", T_CONST),
    (b"return", T_RETURN),
    (b"yield", T_YIELD),
    (b"try", T_TRY),
    (b"catch", T_CATCH),
    (b"finally", T_FINALLY),
    (b"throw", T_THROW),
    (b"if", T_IF),
    (b"elseif", T_ELSEIF),
    (b"endif", T_ENDIF),
    (b"else", T_ELSE),
    (b"while", T_WHILE),
    (b"endwhile", T_ENDWHILE),
    (b"do", T_DO),
    (b"for", T_FOR),
    (b"endfor", T_ENDFOR),
    (b"foreach", T_FOREACH),
    (b"endforeach", T_ENDFOREACH),
    (b"declare", T_DECLARE),
    (b"enddeclare", T_ENDDECLARE),
    (b"instanceof", T_INSTANCEOF),
    (b"as", T_AS),
    (b"switch", T_SWITCH),
    (b"match", T_MATCH),
    (b"endswitch", T_ENDSWITCH),
    (b"case", T_CASE),
    (b"default", T_DEFAULT),
    (b"break", T_BREAK),
    (b"continue", T_CONTINUE),
    (b"goto", T_GOTO),
    (b"echo", T_ECHO),
    (b"print", T_PRINT),
    (b"class", T_CLASS),
    (b"interface", T_INTERFACE),
    (b"trait", T_TRAIT),
    (b"extends", T_EXTENDS),
    (b"implements", T_IMPLEMENTS),
    (b"new", T_NEW),
    (b"clone", T_CLONE),
    (b"var", T_VAR),
    (b"eval", T_EVAL),
    (b"include", T_INCLUDE),
    (b"include_once", T_INCLUDE_ONCE),
    (b"require", T_REQUIRE),
    (b"require_once", T_REQUIRE_ONCE),
    (b"namespace", T_NAMESPACE),
    (b"use", T_USE),
    (b"insteadof", T_INSTEADOF),
    (b"global", T_GLOBAL),
    (b"isset", T_ISSET),
    (b"empty", T_EMPTY),
    (b"__halt_compiler", T_HALT_COMPILER),
    (b"static", T_STATIC),
    (b"abstract", T_ABSTRACT),
    (b"final", T_FINAL),
    (b"private", T_PRIVATE),
    (b"protected", T_PROTECTED),
    (b"public", T_PUBLIC),
    (b"readonly", T_READONLY),
    (b"unset", T_UNSET),
    (b"list", T_LIST),
    (b"array", T_ARRAY),
    (b"callable", T_CALLABLE),
    (b"or", T_LOGICAL_OR),
    (b"and", T_LOGICAL_AND),
    (b"xor", T_LOGICAL_XOR),
    (b"__class__", T_CLASS_C),
    (b"__trait__", T_TRAIT_C),
    (b"__function__", T_FUNC_C),
    (b"__property__", T_PROPERTY_C),
    (b"__method__", T_METHOD_C),
    (b"__line__", T_LINE),
    (b"__file__", T_FILE),
    (b"__dir__", T_DIR),
    (b"__namespace__", T_NS_C),
];

pub const SET_VISIBILITY: &[(&[u8], i64)] = &[
    (b"public(set)", T_PUBLIC_SET),
    (b"protected(set)", T_PROTECTED_SET),
    (b"private(set)", T_PRIVATE_SET),
];

/// Signs of more than one byte, the longer before the shorter.
pub const SIGNS: &[(&[u8], i64)] = &[
    (b"===", T_IS_IDENTICAL),
    (b"!==", T_IS_NOT_IDENTICAL),
    (b"<=>", T_SPACESHIP),
    (b"**=", T_POW_EQUAL),
    (b"<<=", T_SL_EQUAL),
    (b">>=", T_SR_EQUAL),
    (b"??=", T_COALESCE_EQUAL),
    (b"...", T_ELLIPSIS),
    (b"?->", T_NULLSAFE_OBJECT_OPERATOR),
    (b"->", T_OBJECT_OPERATOR),
    (b"::", T_DOUBLE_COLON),
    (b"=>", T_DOUBLE_ARROW),
    (b"++", T_INC),
    (b"--", T_DEC),
    (b"==", T_IS_EQUAL),
    (b"!=", T_IS_NOT_EQUAL),
    (b"<>", T_IS_NOT_EQUAL),
    (b"<=", T_IS_SMALLER_OR_EQUAL),
    (b">=", T_IS_GREATER_OR_EQUAL),
    (b"+=", T_PLUS_EQUAL),
    (b"-=", T_MINUS_EQUAL),
    (b"*=", T_MUL_EQUAL),
    (b"**", T_POW),
    (b"/=", T_DIV_EQUAL),
    (b".=", T_CONCAT_EQUAL),
    (b"%=", T_MOD_EQUAL),
    (b"&=", T_AND_EQUAL),
    (b"|=", T_OR_EQUAL),
    (b"^=", T_XOR_EQUAL),
    (b"|>", T_PIPE),
    (b"||", T_BOOLEAN_OR),
    (b"&&", T_BOOLEAN_AND),
    (b"<<", T_SL),
    (b">>", T_SR),
    (b"??", T_COALESCE),
];

/// What may stand between the brackets of a cast.
pub const CASTS: &[(&[u8], i64)] = &[
    (b"int", T_INT_CAST),
    (b"integer", T_INT_CAST),
    (b"float", T_DOUBLE_CAST),
    (b"double", T_DOUBLE_CAST),
    (b"real", T_DOUBLE_CAST),
    (b"string", T_STRING_CAST),
    (b"binary", T_STRING_CAST),
    (b"array", T_ARRAY_CAST),
    (b"object", T_OBJECT_CAST),
    (b"bool", T_BOOL_CAST),
    (b"boolean", T_BOOL_CAST),
    (b"unset", T_UNSET_CAST),
    (b"void", T_VOID_CAST),
];
