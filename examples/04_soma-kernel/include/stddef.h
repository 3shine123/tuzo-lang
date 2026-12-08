#ifndef _STDDEF_H
#define _STDDEF_H

typedef unsigned long  size_t;
typedef signed long    ptrdiff_t;
typedef int            wchar_t;

/* C11 max_align_t: alignment at least as strict as any fundamental type. */
typedef struct {
    long long   __tuzo_max_align_ll;
    long double __tuzo_max_align_ld;
} max_align_t;

#ifndef NULL
#define NULL ((void *)0)
#endif

#define offsetof(type, member) __builtin_offsetof(type, member)

#endif
