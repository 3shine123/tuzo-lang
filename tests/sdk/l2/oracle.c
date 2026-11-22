#include <stdio.h>
#include <sqlite3.h>
#include <zlib.h>

int main(void) {
    sqlite3 *db = NULL;
    sqlite3_stmt *query = NULL;
    int total = -1;
    if (sqlite3_open(":memory:", &db) == SQLITE_OK &&
        sqlite3_prepare_v2(db, "SELECT SUM(n) FROM (SELECT 19 AS n UNION ALL SELECT 23)",
                           -1, &query, NULL) == SQLITE_OK &&
        sqlite3_step(query) == SQLITE_ROW) {
        total = sqlite3_column_int(query, 0);
    }
    sqlite3_finalize(query);
    sqlite3_close(db);
    if (total < 0) return 1;
    const unsigned char text[] = "hello";
    unsigned long check = crc32(0, Z_NULL, 0);
    check = crc32(check, text, sizeof text - 1);
    printf("%d %08lx\n", total, check);
    return 0;
}
