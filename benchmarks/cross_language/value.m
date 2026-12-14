#import <Foundation/Foundation.h>
#include <stdio.h>
#include <stdlib.h>

typedef unsigned long long U64;

@interface Scorer : NSObject
- (instancetype)initWithSeed:(U64)seed;
- (unsigned)nextScore;
@end

@implementation Scorer {
    U64 _state;
}
- (instancetype)initWithSeed:(U64)seed {
    self = [super init];
    if (self) _state = seed;
    return self;
}
- (unsigned)nextScore {
    U64 state = _state;
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    _state = state;
    return (unsigned)((state ^ (state >> 23)) & 65535);
}
@end

static U64 digest(Scorer *scorer) {
    unsigned counts[32768] = {0};
    for (int i = 0; i < 20000; ++i) {
        unsigned score = [scorer nextScore];
        if (score >= 32768) ++counts[score - 32768];
    }
    U64 hash = 14695981039346656037ULL;
    for (unsigned i = 0; i < 32768; ++i) {
        for (unsigned j = 0; j < counts[i]; ++j) {
            hash = (hash ^ (i + 32768)) * 1099511628211ULL;
        }
    }
    return hash;
}

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    char *end = 0;
    U64 seed = strtoull(argv[1], &end, 10);
    if (seed == 0 || *end) return 2;
    int batches = atoi(argv[2]);
    if (batches != 1 && batches != 40) return 2;
    @autoreleasepool {
        U64 total = 0;
        for (int i = 0; i < batches; ++i) {
            Scorer *scorer = [[Scorer alloc] initWithSeed:seed + (U64)i];
            if (!scorer) return 1;
            total = total * 33 + digest(scorer);
        }
        printf("%llu\n", total);
    }
    return 0;
}
