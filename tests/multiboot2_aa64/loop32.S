/* this just exists to crash gracefully on 32-bit systems */
.globl  start, _start
start:
_start:
        wfi
        b     _start
