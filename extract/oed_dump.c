/* OED Word List extractor for SQLite database build.
 *
 * Usage:
 *   oed-dump OED2.DAT --rows          # CSV: row, primary_key, secondary_hex, locator_word1, locator_word2, entry_start, is_interior
 *   oed-dump OED2.DAT --entries       # big-endian entry_start and length, then tagged text
 *   oed-dump OED2.DAT --locators      # CSV: interior locators and their flattened record bounds
 */

#include "oed_data.h"

#include <errno.h>
#include <inttypes.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void print_usage(const char *prog)
{
    fprintf(stderr, "Usage: %s OED2.DAT --rows\n"
                    "       %s OED2.DAT --entries\n"
                    "       %s OED2.DAT --locators\n", prog, prog, prog);
}

/* Print bytes as hex to a FILE */
static void fprint_hex(FILE *out, const unsigned char *data, size_t len)
{
    for (size_t i = 0; i < len; i++) {
        fprintf(out, "%02x", data[i]);
    }
}

/* Print bytes as string to a FILE, replacing non-printable with . */
static void fprint_string(FILE *out, const unsigned char *data, size_t len)
{
    for (size_t i = 0; i < len; i++) {
        unsigned char c = data[i];
        if (c >= 32 && c <= 126)
            fputc(c, out);
        else
            fputc('.', out);
    }
}

/* State for --rows visitor */
struct rows_state {
    FILE *out;
    uint64_t count;
};

static int rows_visitor(const struct oed_row_info *info, void *context)
{
    struct rows_state *st = context;

    fprintf(st->out, "%" PRIu64 ",", info->row);

    /* Primary key as hex */
    fprint_hex(st->out, info->primary_key, info->primary_key_len);
    fprintf(st->out, ",");

    /* Primary key as string */
    fprint_string(st->out, info->primary_key, info->primary_key_len);
    fprintf(st->out, ",");

    /* Secondary key as hex */
    if (info->secondary_key_len > 0) {
        fprint_hex(st->out, info->secondary_key, info->secondary_key_len);
    }
    fprintf(st->out, ",");

    /* Locators and entry info */
    fprintf(st->out, "0x%08" PRIx32 ",0x%08" PRIx32 ",%" PRIu32 ",%d\n",
            info->locator_word1, info->locator_word2,
            info->entry_start, info->is_interior);

    st->count++;
    return 0; /* Continue enumeration */
}

/* State for --entries visitor */
struct entries_state {
    FILE *disc;
    FILE *out;
    uint64_t count;
    uint32_t *seen_entry_starts;
    size_t seen_capacity;
    size_t seen_count;
};

static int entries_visitor(const struct oed_row_info *info, void *context)
{
    struct entries_state *st = context;

    /* A main row points to its entry's start, which can be record zero. */
    if (!info->is_interior && info->locator_word2 == info->entry_start) {
        /* Check if we've already seen this entry_start */
        bool seen = false;
        for (size_t i = 0; i < st->seen_count; i++) {
            if (st->seen_entry_starts[i] == info->entry_start) {
                seen = true;
                break;
            }
        }
        if (seen)
            return 0;

        /* Read the full entry */
        char *entry = NULL;
        size_t entry_len = 0;
        if (oed_read_entry(st->disc, info->locator_word2, &entry, &entry_len) == 0 && entry) {
            /* Write entry_start as 4-byte big-endian */
            uint32_t be_start = ((info->entry_start >> 24) & 0xFF) |
                                ((info->entry_start >> 16) & 0xFF) << 8 |
                                ((info->entry_start >> 8) & 0xFF) << 16 |
                                (info->entry_start & 0xFF) << 24;
            fwrite(&be_start, 1, 4, st->out);

            /* Write length as 4-byte big-endian */
            uint32_t be_len = ((entry_len >> 24) & 0xFF) |
                              ((entry_len >> 16) & 0xFF) << 8 |
                              ((entry_len >> 8) & 0xFF) << 16 |
                              (entry_len & 0xFF) << 24;
            fwrite(&be_len, 1, 4, st->out);

            /* Write entry text */
            fwrite(entry, 1, entry_len, st->out);

            free(entry);

            /* Record this entry_start as seen */
            if (st->seen_count >= st->seen_capacity) {
                size_t new_cap = st->seen_capacity ? st->seen_capacity * 2 : 4096;
                uint32_t *new_arr = realloc(st->seen_entry_starts, new_cap * sizeof(uint32_t));
                if (!new_arr) {
                    free(st->seen_entry_starts);
                    return -1;
                }
                st->seen_entry_starts = new_arr;
                st->seen_capacity = new_cap;
            }
            st->seen_entry_starts[st->seen_count++] = info->entry_start;
            st->count++;
        }
    }
    return 0; /* Continue enumeration */
}

struct interior_locator {
    uint32_t entry_start;
    uint32_t locator;
};

struct locator_list {
    struct interior_locator *items;
    size_t count;
    size_t capacity;
    bool failed;
};

static int collect_locator(const struct oed_row_info *info, void *context)
{
    struct locator_list *list = context;
    if (!info->is_interior)
        return 0;

    if (list->count == list->capacity) {
        size_t maximum = SIZE_MAX / sizeof *list->items;
        size_t capacity = list->capacity ? list->capacity * 2 : 4096;
        if (list->capacity > maximum / 2 || capacity > maximum) {
            list->failed = true;
            return 1;
        }
        struct interior_locator *items = realloc(list->items, capacity * sizeof *items);
        if (!items) {
            list->failed = true;
            return 1;
        }
        list->items = items;
        list->capacity = capacity;
    }
    list->items[list->count++] = (struct interior_locator){info->entry_start, info->locator_word2};
    return 0;
}

static int compare_locators(const void *left, const void *right)
{
    const struct interior_locator *a = left;
    const struct interior_locator *b = right;
    if (a->entry_start != b->entry_start)
        return a->entry_start < b->entry_start ? -1 : 1;
    return (a->locator > b->locator) - (a->locator < b->locator);
}

struct locator_group {
    const struct interior_locator *next;
    const struct interior_locator *end;
    size_t written;
};

static int print_locator(uint32_t record, size_t byte_start, size_t byte_end, void *context)
{
    struct locator_group *group = context;
    if (group->next == group->end || record < group->next->locator)
        return 0;
    if (record != group->next->locator)
        return 1;
    if (printf("%" PRIu32 ",%" PRIu32 ",%zu,%zu\n",
               group->next->entry_start, record, byte_start, byte_end) < 0)
        return 1;
    group->written++;
    do {
        group->next++;
    } while (group->next != group->end && group->next->locator == record);
    return 0;
}

static int dump_locators(FILE *disc)
{
    struct locator_list list = {0};
    int result = 1;
    if (oed_enumerate_rows(disc, collect_locator, &list) < 0 || list.failed) {
        fprintf(stderr, "Error collecting interior locators\n");
        goto cleanup;
    }
    if (list.count > 1)
        qsort(list.items, list.count, sizeof *list.items, compare_locators);
    if (puts("entry_start,locator,byte_start,byte_end") == EOF)
        goto cleanup;

    size_t written = 0;
    for (size_t i = 0; i < list.count;) {
        uint32_t entry_start = list.items[i].entry_start;
        size_t end = i + 1;
        while (end < list.count && list.items[end].entry_start == entry_start)
            end++;
        struct locator_group group = {list.items + i, list.items + end, 0};
        if (oed_visit_entry_records(disc, entry_start, print_locator, &group) < 0 ||
            group.next != group.end) {
            fprintf(stderr, "Error writing interior offsets for entry %" PRIu32 "\n", entry_start);
            goto cleanup;
        }
        written += group.written;
        i = end;
    }
    if (fflush(stdout) == EOF) {
        perror("Error writing interior offsets");
        goto cleanup;
    }
    fprintf(stderr, "Enumerated %zu distinct interior locators\n", written);
    result = 0;

cleanup:
    free(list.items);
    return result;
}

int main(int argc, char **argv)
{
    if (argc != 3) {
        print_usage(argv[0]);
        return 2;
    }

    const char *disc_path = argv[1];
    const char *mode = argv[2];

    FILE *disc = fopen(disc_path, "rb");
    if (!disc) {
        perror(disc_path);
        return 2;
    }

    if (strcmp(mode, "--rows") == 0) {
        /* CSV header */
        printf("row,primary_key_hex,primary_key_string,secondary_hex,locator_word1,locator_word2,entry_start,is_interior\n");

        struct rows_state st = { .out = stdout, .count = 0 };
        int result = oed_enumerate_rows(disc, rows_visitor, &st);
        if (result < 0) {
            fprintf(stderr, "Error enumerating rows\n");
            fclose(disc);
            return 1;
        }
        fprintf(stderr, "Enumerated %" PRIu64 " rows\n", st.count);

    } else if (strcmp(mode, "--entries") == 0) {
        struct entries_state st = { .disc = disc, .out = stdout, .count = 0,
                                    .seen_entry_starts = NULL, .seen_capacity = 0, .seen_count = 0 };
        int result = oed_enumerate_rows(disc, entries_visitor, &st);
        if (st.seen_entry_starts)
            free(st.seen_entry_starts);
        if (result < 0) {
            fprintf(stderr, "Error enumerating entries\n");
            fclose(disc);
            return 1;
        }
        fprintf(stderr, "Enumerated %" PRIu64 " distinct entries\n", st.count);

    } else if (strcmp(mode, "--locators") == 0) {
        int result = dump_locators(disc);
        fclose(disc);
        return result;
    } else {
        print_usage(argv[0]);
        fclose(disc);
        return 2;
    }

    fclose(disc);
    return 0;
}
