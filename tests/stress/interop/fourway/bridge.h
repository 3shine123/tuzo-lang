#pragma once

#ifdef __cplusplus
extern "C" {
#endif

int tuzo_run(void);
int tuzo_step(int x);
int rust_step(int x);

typedef struct FourwayValue {
    int count;
    int tag;
    double scale;
} FourwayValue;

typedef int (*FourwayCallback)(void *context, int value);

FourwayValue tuzo_transform(FourwayValue value);
FourwayValue rust_transform(FourwayValue value);
int tuzo_call_twice(FourwayCallback callback, void *context, int value);
int tuzo_advanced(int value);
int tuzo_foundation(void);
int cpp_advanced(int value);
int rust_advanced(int value);

#ifdef __cplusplus
}
#endif
