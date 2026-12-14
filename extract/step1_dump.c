/* Step 1 dump utility for OED Word List analysis.
 * Enumerates all rows and dumps required information for the 8 unknowns. */

#include "oed_data.h"

#include <errno.h>
#include <inttypes.h>
#include <limits.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Copied from oed_data.c */
enum {
    DISC_ENTRY_OFFSET = 0x00,
    DISC_ENTRY_MAP_OFFSET = 0x04,
    DISC_WORD_INDEX_OFFSET = 0x10,
    DISC_LOCATOR_OFFSET = 0x14,
    WORD_HEADER_SIZE = 14,
    WORD_TOKEN_COUNT = 256,
    WORD_KEY_DELIMITER = 3,
    ENTRY_HEADER_SIZE = 36,
    ENTRY_BLOCK_HEADER_SIZE = 16,
    HUFFMAN_TABLE_SIZE = 128,
    HUFFMAN_MAX_BITS = 31
};

static uint16_t be16(const unsigned char *p)
{
    return (uint16_t)((uint16_t)p[0] << 8 | p[1]);
}

static uint32_t be32(const unsigned char *p)
{
    return (uint32_t)be16(p) << 16 | be16(p + 2);
}

static int64_t signed_be32(const unsigned char *p)
{
    uint32_t value = be32(p);
    return (int64_t)value - ((value & UINT32_C(0x80000000)) ? INT64_C(0x100000000) : 0);
}

static int read_at(FILE *disc, uint64_t offset, void *buffer, size_t length)
{
    return offset <= LONG_MAX && fseek(disc, (long)offset, SEEK_SET) == 0 &&
           fread(buffer, 1, length, disc) == length;
}

/* Entry bounds from oed_data.c - finds containing entry for a locator */
/* 1020:cc9c opens the record-to-entry map. For its first list, 1028:0532
   selects fixed-width big-endian deltas. 1028:0610 and 1028:081a find
   the containing entry and its start record even for an interior locator. */
static int entry_bounds(FILE *disc, uint32_t locator, uint32_t *first, uint32_t *end)
{
    unsigned char pointer[4], header[40];
    if (!read_at(disc, DISC_ENTRY_MAP_OFFSET, pointer, sizeof pointer))
        return 0;
    uint32_t base = be32(pointer);
    if (!read_at(disc, base, header, sizeof header) ||
        be32(header) != UINT32_C(0x03c53705))
        return 0;
    size_t block_size = be32(header + 4);
    uint32_t starts_offset = be32(header + 16);
    uint32_t blocks_offset = be32(header + 20);
    uint32_t start_bytes = be32(header + 28);
    uint32_t upper_bound = be32(header + 32);
    if (block_size < 10 || block_size > UINT16_MAX || start_bytes % 4 ||
        start_bytes < 8 || start_bytes > UINT16_MAX || be32(header + 24) ||
        locator >= upper_bound)
        return 0;

    size_t low = 0;
    size_t high = start_bytes / 4;
    while (low < high) {
        size_t middle = low + (high - low) / 2;
        if (!read_at(disc, (uint64_t)base + starts_offset + middle * 4, pointer, sizeof pointer))
            return 0;
        if (be32(pointer) <= locator)
            low = middle + 1;
        else
            high = middle;
    }
    if (!low || low == start_bytes / 4)
        return 0;

    unsigned char *block = malloc(block_size);
    if (!block)
        return 0;
    uint64_t offset = (uint64_t)base + blocks_offset + (low - 1) * block_size;
    int found = 0;
    if (read_at(disc, offset, block, block_size)) {
        uint32_t start = be32(block);
        uint32_t limit = be32(block + 4);
        for (size_t i = 8; start <= locator && locator < limit && i + 2 <= block_size; i += 2) {
            uint32_t delta = be16(block + i);
            if (delta > limit - start)
                break;
            if (locator - start < delta) {
                *first = start;
                *end = start + delta;
                found = 1;
                break;
            }
            start += delta;
        }
    }
    free(block);
    return found;
}

/* Structure to hold word block state for enumeration */
struct word_block {
    const unsigned char *prefixes;
    const unsigned char *symbols;
    const unsigned char *end;
    const unsigned char *suffix;
    const unsigned char *const *tokens;
    unsigned char *key;
    size_t key_len;
    size_t key_cap;
};

/* From oed_data.c: next_key generates the next key in a block */
static int next_key(struct word_block *block, size_t row)
{
    unsigned byte = block->prefixes[row / 2];
    size_t length = row % 2 ? byte & 0x0fu : byte >> 4;
    if (length > block->key_len)
        return 0;

    for (;;) {
        if (*block->suffix == '\0') {
            if (++block->symbols == block->end)
                return 0;
            block->suffix = block->tokens[*block->symbols];
            continue;
        }
        if (*block->suffix == '\n')
            break;
        if (length == block->key_cap)
            return 0;
        block->key[length++] = *block->suffix++;
    }
    block->suffix++;
    block->key_len = length;
    return 1;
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

/* Check if a locator is interior to an entry (not at entry start) */
static int is_interior_locator(FILE *disc, uint32_t locator, uint32_t *entry_start)
{
    uint32_t first, end;
    if (!entry_bounds(disc, locator, &first, &end))
        return 0;
    *entry_start = first;
    return locator != first;
}

/* For my_memmem compatibility */
static void *my_memmem(const void *haystack, size_t haystack_len, const void *needle, size_t needle_len)
{
    if (needle_len == 0)
        return (void *)haystack;
    if (haystack_len < needle_len)
        return NULL;

    const unsigned char *h = haystack;
    const unsigned char *n = needle;

    for (size_t i = 0; i <= haystack_len - needle_len; i++) {
        if (h[i] == n[0] && memcmp(h + i, n, needle_len) == 0)
            return (void *)(h + i);
    }
    return NULL;
}

/* Extract <ph> elements from entry text */
static void extract_ph_elements(const char *entry, size_t length,
                                uint32_t headword_row, uint32_t locator,
                                FILE *ph_out)
{
    const char *p = entry;
    const char *end = entry + length;

    while (p < end) {
        const char *ph_start = my_memmem(p, end - p, "<ph>", 4);
        if (!ph_start)
            break;
        const char *ph_end = my_memmem(ph_start + 4, end - (ph_start + 4), "</ph>", 5);
        if (!ph_end)
            break;

        size_t ph_len = ph_end - (ph_start + 4);

        fprintf(ph_out, "ROW=%u LOC=0x%08x PH=", headword_row, locator);
        fwrite(ph_start + 4, 1, ph_len, ph_out);
        fputc('\n', ph_out);

        p = ph_end + 5;
    }
}

int main(int argc, char **argv)
{
    if (argc != 2) {
        fprintf(stderr, "Usage: %s OED2.DAT\n", argv[0]);
        return 2;
    }

    FILE *disc = fopen(argv[1], "rb");
    if (!disc) {
        perror(argv[1]);
        return 2;
    }

    /* Open output files */
    FILE *rows_out = fopen("build/step1_rows.csv", "w");
    FILE *ph_out = fopen("build/step1_ph.txt", "w");
    FILE *stats_out = fopen("build/step1_stats.txt", "w");

    if (!rows_out || !ph_out || !stats_out) {
        perror("Failed to open output files");
        return 2;
    }

    /* Read word index header */
    unsigned char offsets[8];
    unsigned char header[WORD_HEADER_SIZE];
    if (!read_at(disc, DISC_WORD_INDEX_OFFSET, offsets, sizeof offsets)) {
        fprintf(stderr, "Failed to read word index offsets\n");
        return 2;
    }
    uint32_t index_base = be32(offsets);
    uint32_t locator_base = be32(offsets + 4);

    if (!read_at(disc, index_base, header, sizeof header) || be16(header) != 0x0ffa) {
        fprintf(stderr, "Invalid word index header\n");
        return 2;
    }

    size_t skipped_blocks = be16(header + 2);
    size_t count = be16(header + 4);
    size_t block_size = be16(header + 6);
    size_t key_cap = be16(header + 8);
    size_t token_size = be16(header + 10);
    size_t seed_size = be16(header + 12);

    if (!count || !block_size || !key_cap || !token_size || !seed_size) {
        fprintf(stderr, "Invalid word index parameters\n");
        return 2;
    }

    size_t metadata_size = token_size + 4 + 5 * count + seed_size;
    unsigned char *metadata = malloc(metadata_size);
    unsigned char *bytes = malloc(block_size);
    unsigned char *decoded = malloc(key_cap);
    if (!metadata || !bytes || !decoded ||
        !read_at(disc, (uint64_t)index_base + sizeof header, metadata, metadata_size)) {
        fprintf(stderr, "Failed to read metadata\n");
        return 2;
    }

    const unsigned char *tokens[WORD_TOKEN_COUNT];
    const unsigned char *cursor = metadata;
    const unsigned char *token_end = metadata + token_size;
    for (size_t i = 0; i < WORD_TOKEN_COUNT; i++) {
        tokens[i] = cursor;
        cursor = memchr(cursor, '\0', (size_t)(token_end - cursor));
        if (!cursor) {
            fprintf(stderr, "Token parsing failed\n");
            return 2;
        }
        cursor++;
    }

    uint32_t rows_per_block = be32(token_end);
    const unsigned char *deltas = token_end + 4;
    const unsigned char *suffix_offsets = deltas + 4 * count;
    const unsigned char *seed = suffix_offsets + count;
    const unsigned char *seed_end_ptr = seed + seed_size;

    int64_t previous_delta = 0;
    uint64_t row = 0;

    /* Statistics */
    uint64_t total_rows = 0;
    uint64_t distinct_entries = 0;
    uint32_t last_entry_start = 0;
    bool first_entry = true;

    /* Primary key alphabet tracking */
    bool primary_alphabet[256] = {0};

    /* Secondary field tracking - collect unique patterns */
    /* We'll track first ~500 rows' secondary fields */

    /* Pronunciation code tracking */
    typedef struct {
        unsigned char byte;
        uint64_t count;
        char examples[3][64];
        int example_count;
    } ph_byte_stat;

    ph_byte_stat ph_stats[256] = {0};
    for (int i = 0; i < 256; i++) {
        ph_stats[i].byte = (unsigned char)i;
    }

    /* CSV header for rows */
    fprintf(rows_out, "row,primary_key_bytes,primary_key_string,secondary_bytes_hex,locator_word1,locator_word2,entry_start,is_interior\n");

    for (size_t i = 0; i < count; i++) {
        int64_t delta = signed_be32(deltas + i * 4);
        int64_t rows = delta - previous_delta + (i ? rows_per_block : 0);
        previous_delta = delta;

        const unsigned char *seed_end = memchr(seed, '\n', (size_t)(seed_end_ptr - seed));
        if (!seed_end || rows <= 0 || rows >= (int64_t)block_size * 2 - 1)
            break;

        uint64_t offset = index_base + (uint64_t)(skipped_blocks + i) * block_size;
        if (!read_at(disc, offset, bytes, block_size))
            break;

        const unsigned char *symbols = bytes + (size_t)(rows + 1) / 2;
        const unsigned char *suffix = tokens[*symbols];
        size_t suffix_start = suffix_offsets[i];
        size_t seed_len = (size_t)(seed_end - seed);
        if (suffix_start > strlen((const char *)suffix) || seed_len > key_cap)
            break;

        memcpy(decoded, seed, seed_len);
        seed = seed_end + 1;
        struct word_block block = {
            bytes, symbols, bytes + block_size, suffix + suffix_start,
            tokens, decoded, seed_len, key_cap
        };

        for (size_t j = 0; j < (size_t)rows; j++, row++) {
            if (!next_key(&block, j))
                break;

            total_rows++;

            const unsigned char *separator = memchr(decoded, WORD_KEY_DELIMITER, block.key_len);
            size_t primary_len = separator ? (size_t)(separator - decoded) : block.key_len;
            size_t secondary_len = separator ? block.key_len - primary_len - 1 : 0;
            const unsigned char *secondary = separator ? separator + 1 : NULL;

            /* Track primary key alphabet */
            for (size_t k = 0; k < primary_len; k++) {
                primary_alphabet[decoded[k]] = true;
            }

            /* Read locator (8 bytes = two 32-bit words) */
            unsigned char locator_bytes[8];
            if (row > UINT32_MAX ||
                !read_at(disc, locator_base + row * 8, locator_bytes, sizeof locator_bytes)) {
                continue;
            }
            uint32_t locator_word1 = be32(locator_bytes);
            uint32_t locator_word2 = be32(locator_bytes + 4);
            uint32_t locator = locator_word2;  /* The second word is the locator used for entry lookup */

            /* Check if interior locator */
            uint32_t entry_start = 0;
            int interior = is_interior_locator(disc, locator, &entry_start);

            /* Track distinct entries */
            if (first_entry || entry_start != last_entry_start) {
                distinct_entries++;
                last_entry_start = entry_start;
                first_entry = false;
            }

            /* Output row data */
            fprintf(rows_out, "%" PRIu64 ",", row);
            fprint_hex(rows_out, decoded, primary_len);
            fprintf(rows_out, ",");
            fprint_string(rows_out, decoded, primary_len);
            fprintf(rows_out, ",");
            if (secondary_len > 0) {
                fprint_hex(rows_out, secondary, secondary_len);
            }
            fprintf(rows_out, ",0x%08x,0x%08x,%u,%d\n",
                    locator_word1, locator_word2, entry_start, interior);

            /* Read entry and extract <ph> elements (only for first occurrence of each entry) */
            if (!interior || row == 0) {
                char *entry = NULL;
                size_t entry_len = 0;
                if (oed_read_entry(disc, locator, &entry, &entry_len) == 0 && entry) {
                    extract_ph_elements(entry, entry_len, (uint32_t)row, locator, ph_out);
                    free(entry);
                }
            }

            /* Collect pronunciation byte stats from <ph> elements */
            /* This is done in extract_ph_elements via ph_out, we'll post-process */
        }
    }

    /* Write statistics */
    fprintf(stats_out, "=== Step 1 Statistics ===\n\n");
    fprintf(stats_out, "Total rows: %" PRIu64 "\n", total_rows);
    fprintf(stats_out, "Distinct entries (by entry_start): %" PRIu64 "\n\n", distinct_entries);

    fprintf(stats_out, "Primary key alphabet (distinct bytes):\n");
    int alphabet_count = 0;
    for (int i = 0; i < 256; i++) {
        if (primary_alphabet[i]) {
            fprintf(stats_out, "  0x%02x (%c)\n", i, (i >= 32 && i <= 126) ? i : '.');
            alphabet_count++;
        }
    }
    fprintf(stats_out, "Total distinct bytes: %d\n\n", alphabet_count);

    fclose(rows_out);
    fclose(ph_out);
    fclose(stats_out);
    free(decoded);
    free(bytes);
    free(metadata);
    fclose(disc);

    printf("Done. Total rows: %" PRIu64 ", Distinct entries: %" PRIu64 "\n", total_rows, distinct_entries);
    return 0;
}
