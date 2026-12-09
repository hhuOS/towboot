/*
 * This file exists to push the kernel higher (to 1 GiB), so that it doesn't clash with MMIO.
 * But the Multiboot header needs to be before 8 KiB.
 *
 * This is based on https://github.com/simonMkraemer/D3OS/blob/3988ceed44be133bae8e239d3c50245b332089ee/os/kernel/link/aarch64.ld.
 */

PHDRS {
    text PT_LOAD;
    data PT_LOAD;
    bss PT_LOAD;
}

SECTIONS {
    . = 0x40000000;

    .boot : {
        KEEP(*(.boot*))
    } :text
    
    .text ALIGN (4K) : {
        *(.text*)
    } :text

    .bss ALIGN (4K) : {
        *(.bss*)
    } :bss
    
    .data ALIGN (4K) : {
        *(.data*)
    } :data
    
    /DISCARD/ : {
        *(.note.gnu.build-id)
    }
}

