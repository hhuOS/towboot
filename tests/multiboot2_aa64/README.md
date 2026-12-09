# multiboot2, but with EFI aarch64 entry

This is the example kernel taken from [the Multiboot 2 specification](https://www.gnu.org/software/grub/manual/multiboot2/multiboot.html#Example-OS-code),
but altered to be a 64-bit ARM kernel that starts with an EFI entry tag.

It also prints to the serial output (UART).
