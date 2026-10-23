"""Key codes (`K_*`), generated from the library's key table by scripts/gen_keys.py. Do not edit.

A key code names a *position* on the keyboard, not the character it types: the key in the "A" place
on a US keyboard is always `K_a`, whatever the layout (so WASD works everywhere). To receive typed
characters, use `TEXTINPUT` events. `KEY_NAMES` maps each code to a human-readable name.
"""

K_BACKSPACE = 8
K_TAB = 9
K_RETURN = 13
K_PAUSE = 19
K_ESCAPE = 27
K_SPACE = 32
K_QUOTE = 39
K_COMMA = 44
K_MINUS = 45
K_PERIOD = 46
K_SLASH = 47
K_0 = 48
K_1 = 49
K_2 = 50
K_3 = 51
K_4 = 52
K_5 = 53
K_6 = 54
K_7 = 55
K_8 = 56
K_9 = 57
K_SEMICOLON = 59
K_EQUALS = 61
K_LEFTBRACKET = 91
K_BACKSLASH = 92
K_RIGHTBRACKET = 93
K_BACKQUOTE = 96
K_a = 97
K_b = 98
K_c = 99
K_d = 100
K_e = 101
K_f = 102
K_g = 103
K_h = 104
K_i = 105
K_j = 106
K_k = 107
K_l = 108
K_m = 109
K_n = 110
K_o = 111
K_p = 112
K_q = 113
K_r = 114
K_s = 115
K_t = 116
K_u = 117
K_v = 118
K_w = 119
K_x = 120
K_y = 121
K_z = 122
K_DELETE = 127
K_KP0 = 256
K_KP1 = 257
K_KP2 = 258
K_KP3 = 259
K_KP4 = 260
K_KP5 = 261
K_KP6 = 262
K_KP7 = 263
K_KP8 = 264
K_KP9 = 265
K_KP_PERIOD = 266
K_KP_DIVIDE = 267
K_KP_MULTIPLY = 268
K_KP_MINUS = 269
K_KP_PLUS = 270
K_KP_ENTER = 271
K_KP_EQUALS = 272
K_UP = 273
K_DOWN = 274
K_RIGHT = 275
K_LEFT = 276
K_INSERT = 277
K_HOME = 278
K_END = 279
K_PAGEUP = 280
K_PAGEDOWN = 281
K_F1 = 282
K_F2 = 283
K_F3 = 284
K_F4 = 285
K_F5 = 286
K_F6 = 287
K_F7 = 288
K_F8 = 289
K_F9 = 290
K_F10 = 291
K_F11 = 292
K_F12 = 293
K_F13 = 294
K_F14 = 295
K_F15 = 296
K_NUMLOCK = 300
K_CAPSLOCK = 301
K_SCROLLLOCK = 302
K_RSHIFT = 303
K_LSHIFT = 304
K_RCTRL = 305
K_LCTRL = 306
K_RALT = 307
K_LALT = 308
K_LSUPER = 311
K_RSUPER = 312
K_HELP = 315
K_PRINTSCREEN = 316
K_MENU = 319
K_POWER = 320
K_F16 = 330
K_F17 = 331
K_F18 = 332
K_F19 = 333
K_F20 = 334
K_F21 = 335
K_F22 = 336
K_F23 = 337
K_F24 = 338
K_F25 = 339
K_F26 = 340
K_F27 = 341
K_F28 = 342
K_F29 = 343
K_F30 = 344
K_F31 = 345
K_F32 = 346
K_F33 = 347
K_F34 = 348
K_F35 = 349
K_INTL_BACKSLASH = 400
K_INTL_RO = 401
K_INTL_YEN = 402
K_CONVERT = 403
K_KANA = 404
K_LANG1 = 405
K_LANG2 = 406
K_LANG3 = 407
K_LANG4 = 408
K_LANG5 = 409
K_NONCONVERT = 410
K_FN = 411
K_FNLOCK = 412
K_KP_BACKSPACE = 413
K_KP_CLEAR = 414
K_KP_CLEARENTRY = 415
K_KP_COMMA = 416
K_KP_HASH = 417
K_KP_MEMADD = 418
K_KP_MEMCLEAR = 419
K_KP_MEMRECALL = 420
K_KP_MEMSTORE = 421
K_KP_MEMSUBTRACT = 422
K_KP_LEFTPAREN = 423
K_KP_RIGHTPAREN = 424
K_KP_STAR = 425
K_BROWSER_BACK = 426
K_BROWSER_FAVORITES = 427
K_BROWSER_FORWARD = 428
K_BROWSER_HOME = 429
K_BROWSER_REFRESH = 430
K_BROWSER_SEARCH = 431
K_BROWSER_STOP = 432
K_EJECT = 433
K_LAUNCH_APP1 = 434
K_LAUNCH_APP2 = 435
K_LAUNCH_MAIL = 436
K_MEDIA_PLAY_PAUSE = 437
K_MEDIA_SELECT = 438
K_MEDIA_STOP = 439
K_MEDIA_NEXT = 440
K_MEDIA_PREVIOUS = 441
K_SLEEP = 442
K_VOLUME_DOWN = 443
K_VOLUME_MUTE = 444
K_VOLUME_UP = 445
K_WAKEUP = 446
K_META = 447
K_HYPER = 448
K_TURBO = 449
K_ABORT = 450
K_RESUME = 451
K_SUSPEND = 452
K_AGAIN = 453
K_COPY = 454
K_CUT = 455
K_FIND = 456
K_OPEN = 457
K_PASTE = 458
K_PROPS = 459
K_SELECT = 460
K_UNDO = 461
K_HIRAGANA = 462
K_KATAKANA = 463

KEY_NAMES = {
    8: 'backspace',
    9: 'tab',
    13: 'return',
    19: 'pause',
    27: 'escape',
    32: 'space',
    39: "'",
    44: ',',
    45: '-',
    46: '.',
    47: '/',
    48: '0',
    49: '1',
    50: '2',
    51: '3',
    52: '4',
    53: '5',
    54: '6',
    55: '7',
    56: '8',
    57: '9',
    59: ';',
    61: '=',
    91: '[',
    92: '\\',
    93: ']',
    96: '`',
    97: 'a',
    98: 'b',
    99: 'c',
    100: 'd',
    101: 'e',
    102: 'f',
    103: 'g',
    104: 'h',
    105: 'i',
    106: 'j',
    107: 'k',
    108: 'l',
    109: 'm',
    110: 'n',
    111: 'o',
    112: 'p',
    113: 'q',
    114: 'r',
    115: 's',
    116: 't',
    117: 'u',
    118: 'v',
    119: 'w',
    120: 'x',
    121: 'y',
    122: 'z',
    127: 'delete',
    256: 'keypad 0',
    257: 'keypad 1',
    258: 'keypad 2',
    259: 'keypad 3',
    260: 'keypad 4',
    261: 'keypad 5',
    262: 'keypad 6',
    263: 'keypad 7',
    264: 'keypad 8',
    265: 'keypad 9',
    266: 'keypad .',
    267: 'keypad /',
    268: 'keypad *',
    269: 'keypad -',
    270: 'keypad +',
    271: 'keypad enter',
    272: 'keypad =',
    273: 'up',
    274: 'down',
    275: 'right',
    276: 'left',
    277: 'insert',
    278: 'home',
    279: 'end',
    280: 'page up',
    281: 'page down',
    282: 'f1',
    283: 'f2',
    284: 'f3',
    285: 'f4',
    286: 'f5',
    287: 'f6',
    288: 'f7',
    289: 'f8',
    290: 'f9',
    291: 'f10',
    292: 'f11',
    293: 'f12',
    294: 'f13',
    295: 'f14',
    296: 'f15',
    300: 'num lock',
    301: 'caps lock',
    302: 'scroll lock',
    303: 'right shift',
    304: 'left shift',
    305: 'right ctrl',
    306: 'left ctrl',
    307: 'right alt',
    308: 'left alt',
    311: 'left super',
    312: 'right super',
    315: 'help',
    316: 'print screen',
    319: 'menu',
    320: 'power',
    330: 'f16',
    331: 'f17',
    332: 'f18',
    333: 'f19',
    334: 'f20',
    335: 'f21',
    336: 'f22',
    337: 'f23',
    338: 'f24',
    339: 'f25',
    340: 'f26',
    341: 'f27',
    342: 'f28',
    343: 'f29',
    344: 'f30',
    345: 'f31',
    346: 'f32',
    347: 'f33',
    348: 'f34',
    349: 'f35',
    400: 'international backslash',
    401: 'international ro',
    402: 'international yen',
    403: 'convert',
    404: 'kana',
    405: 'language 1',
    406: 'language 2',
    407: 'language 3',
    408: 'language 4',
    409: 'language 5',
    410: 'non-convert',
    411: 'fn',
    412: 'fn lock',
    413: 'keypad backspace',
    414: 'keypad clear',
    415: 'keypad clear entry',
    416: 'keypad ,',
    417: 'keypad #',
    418: 'keypad memory add',
    419: 'keypad memory clear',
    420: 'keypad memory recall',
    421: 'keypad memory store',
    422: 'keypad memory subtract',
    423: 'keypad (',
    424: 'keypad )',
    425: 'keypad star',
    426: 'browser back',
    427: 'browser favorites',
    428: 'browser forward',
    429: 'browser home',
    430: 'browser refresh',
    431: 'browser search',
    432: 'browser stop',
    433: 'eject',
    434: 'launch app 1',
    435: 'launch app 2',
    436: 'launch mail',
    437: 'play/pause',
    438: 'media select',
    439: 'media stop',
    440: 'next track',
    441: 'previous track',
    442: 'sleep',
    443: 'volume down',
    444: 'volume mute',
    445: 'volume up',
    446: 'wake up',
    447: 'meta',
    448: 'hyper',
    449: 'turbo',
    450: 'abort',
    451: 'resume',
    452: 'suspend',
    453: 'again',
    454: 'copy',
    455: 'cut',
    456: 'find',
    457: 'open',
    458: 'paste',
    459: 'props',
    460: 'select',
    461: 'undo',
    462: 'hiragana',
    463: 'katakana',
}
