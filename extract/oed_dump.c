/* OED Word List extractor for SQLite database build.
 *
 * Usage:
 *   oed-dump OED2.DAT --rows          # CSV: row, primary_key, secondary_hex, locator_word1, locator_word2, entry_start, is_interior
 *   oed-dump OED2.DAT --entries       # big-endian entry_start and length, then tagged text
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
                    "       %s OED2.DAT --entries\n", prog, prog);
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

    } else {
        print_usage(argv[0]);
        fclose(disc);
        return 2;
    }

    fclose(disc);
    return 0;
}
