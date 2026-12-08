#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <CoreGraphics/CGAffineTransform.h>

_Static_assert(sizeof(struct stat) > 16, "struct stat must exercise indirect ABI");

#ifdef SDK_MIXED_ABI
extern int sdk_format(char *buffer, size_t capacity, const char *format, ...);
extern ldiv_t sdk_quotient(ldiv_t operands);
extern struct stat sdk_resize_stat(struct stat value, off_t delta);
extern CGPoint sdk_transform_point(CGPoint point, CGFloat scale);
extern CGRect sdk_transform_rect(CGRect rect, CGAffineTransform transform);
extern CGRect sdk_call_rect(CGRect (*apply)(CGRect, CGAffineTransform),
                            CGRect rect, CGAffineTransform transform);
#else
static int sdk_format(char *buffer, size_t capacity, const char *format, ...) {
    va_list args;
    va_start(args, format);
    int result = vsnprintf(buffer, capacity, format, args);
    va_end(args);
    return result;
}

static ldiv_t sdk_quotient(ldiv_t operands) {
    return ldiv(operands.quot, operands.rem);
}
static struct stat sdk_resize_stat(struct stat value, off_t delta) {
    value.st_size += delta;
    return value;
}

static CGPoint sdk_transform_point(CGPoint point, CGFloat scale) {
    return (CGPoint){ point.x * scale + 0.25, point.y - scale };
}

static CGRect sdk_transform_rect(CGRect rect, CGAffineTransform transform) {
    return CGRectApplyAffineTransform(rect, transform);
}

static CGRect sdk_call_rect(CGRect (*apply)(CGRect, CGAffineTransform),
                            CGRect rect, CGAffineTransform transform) {
    return apply(rect, transform);
}
#endif

static CGRect clang_transform_rect(CGRect rect, CGAffineTransform transform) {
    CGRect bounds = CGRectApplyAffineTransform(rect, transform);
    bounds.origin.x += 0.5;
    bounds.size.height += 1.0;
    return bounds;
}

static int check_stat(void) {
    const struct stat input = {
        .st_dev = 3, .st_mode = 0640, .st_nlink = 2, .st_ino = 8589934601ULL,
        .st_uid = 503, .st_gid = 20, .st_rdev = 7,
        .st_atimespec = { 11, 12 }, .st_mtimespec = { 21, 22 },
        .st_ctimespec = { 31, 32 }, .st_birthtimespec = { 41, 42 },
        .st_size = 1099511627793LL, .st_blocks = 9, .st_blksize = 4096,
        .st_flags = 17, .st_gen = 19, .st_lspare = -23, .st_qspare = { 29, -31 },
    };
    struct stat value = input;
    struct stat resized = sdk_resize_stat(value, -97);
    if (value.st_size != input.st_size || resized.st_size != 1099511627696LL)
        return 1;

#define CHECK_FIELD(field) do { if (resized.field != input.field) return 1; } while (0)
    CHECK_FIELD(st_dev);
    CHECK_FIELD(st_mode);
    CHECK_FIELD(st_nlink);
    CHECK_FIELD(st_ino);
    CHECK_FIELD(st_uid);
    CHECK_FIELD(st_gid);
    CHECK_FIELD(st_rdev);
    CHECK_FIELD(st_atimespec.tv_sec);
    CHECK_FIELD(st_atimespec.tv_nsec);
    CHECK_FIELD(st_mtimespec.tv_sec);
    CHECK_FIELD(st_mtimespec.tv_nsec);
    CHECK_FIELD(st_ctimespec.tv_sec);
    CHECK_FIELD(st_ctimespec.tv_nsec);
    CHECK_FIELD(st_birthtimespec.tv_sec);
    CHECK_FIELD(st_birthtimespec.tv_nsec);
    CHECK_FIELD(st_blocks);
    CHECK_FIELD(st_blksize);
    CHECK_FIELD(st_flags);
    CHECK_FIELD(st_gen);
    CHECK_FIELD(st_lspare);
    CHECK_FIELD(st_qspare[0]);
    CHECK_FIELD(st_qspare[1]);
#undef CHECK_FIELD
    puts("stat ABI ok");
    return 0;
}

int main(void) {
    ldiv_t operands = { .quot = -1099511627793L, .rem = 9L };
    ldiv_t result = sdk_quotient(operands);
    printf("%ld %ld\n", result.quot, result.rem);
    if (result.quot != -122167958643L || result.rem != -6L)
        return 1;
    if (check_stat())
        return 1;
    CGPoint point = { 3.5, -1.25 };
    CGPoint transformed = sdk_transform_point(point, -2.0);
    if (transformed.x != -6.75 || transformed.y != 0.75)
        return 1;
    puts("CGPoint ABI ok");
    CGRect rect = { { 2.5, -3.0 }, { 4.0, 1.5 } };
    CGAffineTransform transform = { 0.0, 2.0, -3.0, 0.0, 5.0, -7.0 };
    CGRect bounds = sdk_transform_rect(rect, transform);
    if (bounds.origin.x != 9.5 || bounds.origin.y != -2.0 ||
        bounds.size.width != 4.5 || bounds.size.height != 8.0)
        return 1;
    puts("CGRect ABI ok");
    CGRect callback_bounds = sdk_call_rect(clang_transform_rect, rect, transform);
    if (callback_bounds.origin.x != 10.0 || callback_bounds.origin.y != -2.0 ||
        callback_bounds.size.width != 4.5 || callback_bounds.size.height != 9.0)
        return 1;
    puts("CGRect callback ABI ok");
    char buffer[32];
    short count = -17;
    float amount = 2.25f;
    const char *label = "sdk";
    int length = sdk_format(buffer, sizeof buffer, "%d %.2f %s", count, amount, label);
    if (length != 12 || strcmp(buffer, "-17 2.25 sdk") != 0)
        return 1;
    length = sdk_format(buffer, 5, "%d %.2f %s", count, amount, label);
    if (length != 12 || strcmp(buffer, "-17 ") != 0)
        return 1;
    puts("va_list ABI ok");
    return 0;
}
