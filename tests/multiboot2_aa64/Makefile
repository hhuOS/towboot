CC=aarch64-linux-gnu-gcc
SHARED_FLAGS=-nostdinc -fno-builtin -ffreestanding -no-pie
CFLAGS=$(SHARED_FLAGS)
ASFLAGS=$(SHARED_FLAGS)
LDFLAGS=-nostdlib -T script.ld -zmax-page-size=0x1000

kernel: boot.o loop32.o
#	$(CC) $(CFLAGS) $(LDFLAGS) $^ -o $@
#	aarch64-linux-gnu-objcopy --remove-section .note.gnu.build-id $@

loop32.o:
	aarch64-linux-gnu-as -march=armv8-a -o loop32.o loop32.S
