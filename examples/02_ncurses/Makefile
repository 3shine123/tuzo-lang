TUZOC ?= ../../target/debug/tuzoc
BUILD ?= ../../target/examples/ncurses
UNAME_S := $(shell uname -s)
ifeq ($(UNAME_S),Darwin)
NCURSES ?= /opt/homebrew/opt/ncurses
NCURSES_CFLAGS = -I$(NCURSES)/include
NCURSES_LIBS = -L$(NCURSES)/lib -lncurses
else
NCURSES_CFLAGS = $(shell pkg-config --cflags ncurses)
NCURSES_LIBS = $(shell pkg-config --libs ncurses)
PLATFORM_LIBS = -lBlocksRuntime -lm -latomic
endif

WRAPPER = ../../include/Terminal/Ncurses.htu ../../include/Terminal/Ncurses.tuzo

all: ncurses_demo

ncurses_demo: $(BUILD)/ncurses_demo

$(BUILD)/ncurses_demo: ncurses_demo.tuzo $(WRAPPER) $(TUZOC) Makefile
	mkdir -p "$(BUILD)"
	$(TUZOC) $(NCURSES_CFLAGS) -fno-tuzo-arc $< $(NCURSES_LIBS) -o "$@"

asan: $(BUILD)/ncurses_demo_asan

$(BUILD)/ncurses_demo_asan: ncurses_demo.tuzo $(WRAPPER) $(TUZOC) Makefile ../../include/tuzo/runtime.c
	mkdir -p "$(BUILD)"
	$(TUZOC) $(NCURSES_CFLAGS) -rewrite-tuzo $< -fno-tuzo-arc -o "$(BUILD)/ncurses_demo.c"
	clang -std=c99 -fblocks -Wno-incompatible-pointer-types -fsanitize=address -g \
		-I../../include $(NCURSES_CFLAGS) "$(BUILD)/ncurses_demo.c" \
		../../include/tuzo/runtime.c $(NCURSES_LIBS) $(PLATFORM_LIBS) -o "$@"

run: ncurses_demo
	"$(BUILD)/ncurses_demo"

clean:
	rm -f "$(BUILD)/ncurses_demo" "$(BUILD)/ncurses_demo.c" "$(BUILD)/ncurses_demo_asan"

.PHONY: all ncurses_demo asan run clean
