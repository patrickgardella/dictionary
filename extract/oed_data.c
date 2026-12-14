#include "oed_data.h"

#include <limits.h>
#include <stdlib.h>
#include <string.h>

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

/* 1020:57b2 seeds the previous key and token cursor. 1020:5e54 keeps the
   indicated prefix and appends the suffix, which can span dictionary tokens. */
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

/* Internal structure to hold enumeration state shared between the enumerator
   and the find_headword wrapper. */
struct enum_state {
    FILE *disc;
    uint32_t index_base;
    uint32_t locator_base;
    size_t skipped_blocks;
    size_t count;
    size_t block_size;
    size_t key_cap;
    size_t token_size;
    size_t seed_size;
    unsigned char *metadata;
    unsigned char *bytes;
    unsigned char *decoded;
    const unsigned char *tokens[WORD_TOKEN_COUNT];
    const unsigned char *const *tokens_ptr;
    uint32_t rows_per_block;
    const unsigned char *deltas;
    const unsigned char *suffix_offsets;
    const unsigned char *seed;
    const unsigned char *seed_end_ptr;
    int64_t previous_delta;
    uint64_t row;
    oed_row_visitor visitor;
    void *context;
};

/* Read one block and process its rows. Returns 0 to continue, non-zero to stop (or -1 on error). */
static int process_block(struct enum_state *st, size_t block_index)
{
    int64_t delta = signed_be32(st->deltas + block_index * 4);
    int64_t rows = delta - st->previous_delta + (block_index ? st->rows_per_block : 0);
    st->previous_delta = delta;

    const unsigned char *seed_end = memchr(st->seed, '\n', (size_t)(st->seed_end_ptr - st->seed));
    if (!seed_end || rows <= 0 || rows >= (int64_t)st->block_size * 2 - 1)
        return -1;

    uint64_t offset = st->index_base + (uint64_t)(st->skipped_blocks + block_index) * st->block_size;
    if (!read_at(st->disc, offset, st->bytes, st->block_size))
        return -1;

    const unsigned char *symbols = st->bytes + (size_t)(rows + 1) / 2;
    const unsigned char *suffix = st->tokens[*symbols];
    size_t suffix_start = st->suffix_offsets[block_index];
    size_t seed_len = (size_t)(seed_end - st->seed);
    if (suffix_start > strlen((const char *)suffix) || seed_len > st->key_cap)
        return -1;

    memcpy(st->decoded, st->seed, seed_len);
    st->seed = seed_end + 1;
    struct word_block block = {
        st->bytes, symbols, st->bytes + st->block_size, suffix + suffix_start,
        st->tokens_ptr, st->decoded, seed_len, st->key_cap
    };

    for (size_t j = 0; j < (size_t)rows; j++, st->row++) {
        if (!next_key(&block, j))
            return -1;

        const unsigned char *separator = memchr(st->decoded, WORD_KEY_DELIMITER, block.key_len);
        size_t primary_len = separator ? (size_t)(separator - st->decoded) : block.key_len;
        size_t secondary_len = separator ? block.key_len - primary_len - 1 : 0;
        const unsigned char *secondary = separator ? separator + 1 : NULL;

        /* Read locator (8 bytes = two 32-bit words) */
        unsigned char locator_bytes[8];
        if (st->row > UINT32_MAX ||
            !read_at(st->disc, st->locator_base + st->row * 8, locator_bytes, sizeof locator_bytes)) {
            return -1;
        }
        uint32_t locator_word1 = be32(locator_bytes);
        uint32_t locator_word2 = be32(locator_bytes + 4);

        /* Check if interior locator */
        uint32_t entry_start = 0;
        uint32_t entry_end = 0;
        int interior = 0;
        if (locator_word2 != 0) {
            if (oed_entry_bounds(st->disc, locator_word2, &entry_start, &entry_end)) {
                interior = (locator_word2 != entry_start);
            }
        }

        struct oed_row_info info = {
            .row = st->row,
            .primary_key = st->decoded,
            .primary_key_len = primary_len,
            .secondary_key = secondary,
            .secondary_key_len = secondary_len,
            .locator_word1 = locator_word1,
            .locator_word2 = locator_word2,
            .entry_start = entry_start,
            .is_interior = interior
        };

        if (st->visitor(&info, st->context))
            return 1; /* Stop enumeration */
    }
    return 0;
}

/* Enumerate all rows in the Word List, calling visitor for each. */
int oed_enumerate_rows(FILE *disc, oed_row_visitor visit, void *context)
{
    unsigned char offsets[8];
    unsigned char header[WORD_HEADER_SIZE];
    if (!read_at(disc, DISC_WORD_INDEX_OFFSET, offsets, sizeof offsets))
        return -1;
    uint32_t index_base = be32(offsets);
    uint32_t locator_base = be32(offsets + 4);
    if (!read_at(disc, index_base, header, sizeof header) || be16(header) != 0x0ffa)
        return -1;

    size_t skipped_blocks = be16(header + 2);
    size_t count = be16(header + 4);
    size_t block_size = be16(header + 6);
    size_t key_cap = be16(header + 8);
    size_t token_size = be16(header + 10);
    size_t seed_size = be16(header + 12);
    if (!count || !block_size || !key_cap || !token_size || !seed_size)
        return -1;

    size_t metadata_size = token_size + 4 + 5 * count + seed_size;
    unsigned char *metadata = malloc(metadata_size);
    unsigned char *bytes = malloc(block_size);
    unsigned char *decoded = malloc(key_cap);
    if (!metadata || !bytes || !decoded)
        goto cleanup_fail;

    if (!read_at(disc, (uint64_t)index_base + sizeof header, metadata, metadata_size))
        goto cleanup_fail;

    const unsigned char *tokens[WORD_TOKEN_COUNT];
    const unsigned char *cursor = metadata;
    const unsigned char *token_end = metadata + token_size;
    for (size_t i = 0; i < WORD_TOKEN_COUNT; i++) {
        tokens[i] = cursor;
        cursor = memchr(cursor, '\0', (size_t)(token_end - cursor));
        if (!cursor)
            goto cleanup_fail;
        cursor++;
    }

    uint32_t rows_per_block = be32(token_end);
    const unsigned char *deltas = token_end + 4;
    const unsigned char *suffix_offsets = deltas + 4 * count;
    const unsigned char *seed = suffix_offsets + count;
    const unsigned char *seed_end_ptr = seed + seed_size;

    struct enum_state st = {
        .disc = disc,
        .index_base = index_base,
        .locator_base = locator_base,
        .skipped_blocks = skipped_blocks,
        .count = count,
        .block_size = block_size,
        .key_cap = key_cap,
        .token_size = token_size,
        .seed_size = seed_size,
        .metadata = metadata,
        .bytes = bytes,
        .decoded = decoded,
        .rows_per_block = rows_per_block,
        .deltas = deltas,
        .suffix_offsets = suffix_offsets,
        .seed = seed,
        .seed_end_ptr = seed_end_ptr,
        .previous_delta = 0,
        .row = 0,
        .visitor = visit,
        .context = context
    };
    memcpy(st.tokens, tokens, sizeof(tokens));
    st.tokens_ptr = st.tokens;

    int result = 0;
    for (size_t i = 0; i < count; i++) {
        int status = process_block(&st, i);
        if (status != 0) {
            result = status > 0 ? 0 : -1;
            break;
        }
    }

    free(decoded);
    free(bytes);
    free(metadata);
    return result;

cleanup_fail:
    free(decoded);
    free(bytes);
    free(metadata);
    return -1;
}

/* --- oed_find_headword rewritten to use the enumerator --- */

struct find_context {
    const char *key;
    size_t key_len;
    oed_match_visitor visit;
    void *context;
    int found;
};

static int find_visitor(const struct oed_row_info *info, void *context)
{
    struct find_context *fc = context;
    if (fc->key_len != info->primary_key_len)
        return 0;
    if (memcmp(fc->key, info->primary_key, info->primary_key_len) != 0)
        return 0;

    struct oed_match match = {(uint32_t)info->row, info->locator_word2};
    if (fc->visit(match, fc->context)) {
        fc->found = 1;
        return 1; /* Stop enumeration */
    }
    return 0;
}

/* Read the default list described by 1020:3494. The search compares the
   primary key before the secondary fields used by the original UI. */
int oed_find_headword(FILE *disc, const char *key, oed_match_visitor visit, void *context)
{
    struct find_context fc = {
        .key = key,
        .key_len = strlen(key),
        .visit = visit,
        .context = context,
        .found = 0
    };
    int result = oed_enumerate_rows(disc, find_visitor, &fc);
    return result < 0 ? -1 : 0;
}

/* --- Entry bounds --- */

struct entry_header {
    uint32_t first;
    uint32_t block_count;
    uint32_t record_count;
    uint32_t records_per_block;
    uint32_t checkpoint_count;
    uint32_t block_size;
};

/* 1020:cc9c opens the record-to-entry map. For its first list, 1028:0532
   selects fixed-width big-endian deltas. 1028:0610 and 1028:081a find
   the containing entry and its start record even for an interior locator. */
int oed_entry_bounds(FILE *disc, uint32_t locator, uint32_t *first, uint32_t *end)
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

/* --- Entry reading (unchanged) --- */

struct token {
    const unsigned char *data;
    size_t length;
};

struct bit_reader {
    const unsigned char *data;
    uint64_t length;
    uint64_t position;
    uint32_t counts[HUFFMAN_MAX_BITS];
    size_t levels;
};

enum {
    SYMBOL_END = -1,
    SYMBOL_INVALID = -2
};

/* 1020:28c2 constructs canonical code intervals. 1020:1f9a reads bits
   high bit first and maps the matching interval to a token index. */
static int read_symbol(struct bit_reader *bits)
{
    uint64_t code = 0;
    uint64_t first = 0;
    uint32_t index = 0;
    for (size_t i = 0; i < bits->levels; i++) {
        if (bits->position == bits->length)
            return SYMBOL_END;
        uint64_t position = bits->position++;
        code = (code << 1) | ((bits->data[position / 8] >> (7 - position % 8)) & 1u);
        first <<= 1;
        uint32_t count = bits->counts[i];
        if (first <= code && code < first + count)
            return (int)(index + code - first);
        first += count;
        index += count;
    }
    return SYMBOL_INVALID;
}

static int append_token(char **text, size_t *length, size_t *capacity, struct token token)
{
    if (token.length > SIZE_MAX - *length)
        return 0;
    size_t needed = *length + token.length;
    if (needed > *capacity) {
        size_t grown = *capacity <= SIZE_MAX / 2 ? *capacity * 2 : SIZE_MAX;
        if (grown < needed)
            grown = needed;
        char *out = realloc(*text, grown);
        if (!out)
            return 0;
        *text = out;
        *capacity = grown;
    }
    memcpy(*text + *length, token.data, token.length);
    *length = needed;
    return 1;
}

/* Return 1 for a complete entry, 0 to continue in the next block, or -1
   for malformed data. 1020:2270 splits the token table and 1020:1e3e
   uses a checkpoint to restart near the requested record. */
static int decode_block(const struct entry_header *header, unsigned char *block,
                        uint32_t record, uint32_t entry_end,
                        char **entry, size_t *length, size_t *capacity,
                        oed_record_visitor visit, void *context)
{
    uint32_t first = be32(block);
    uint32_t records = be32(block + 4);
    uint32_t token_size = be32(block + 8);
    uint32_t token_count = be32(block + 12);
    uint64_t table_offset = ENTRY_BLOCK_HEADER_SIZE + (uint64_t)token_size;
    uint64_t stream_offset = table_offset + HUFFMAN_TABLE_SIZE + 4 * (uint64_t)header->checkpoint_count;
    if (stream_offset >= header->block_size || !token_count || token_count > token_size)
        return -1;

    struct token *tokens = malloc((size_t)token_count * sizeof *tokens);
    if (!tokens)
        return -1;
    int result = -1;
    unsigned char *cursor = block + ENTRY_BLOCK_HEADER_SIZE;
    unsigned char *table = block + table_offset;
    for (size_t i = 0; i < token_count; i++) {
        unsigned char *start = cursor;
        while (cursor < table && !(*cursor & 0x80u))
            cursor++;
        if (cursor == table)
            goto cleanup;
        *cursor++ &= 0x7fu;
        tokens[i] = (struct token){start, (size_t)(cursor - start)};
    }

    struct bit_reader bits = {0};
    bits.data = block + stream_offset;
    bits.length = (header->block_size - stream_offset) * 8;
    bits.levels = be32(table);
    if (!bits.levels || bits.levels > HUFFMAN_MAX_BITS)
        goto cleanup;
    uint64_t total = 0;
    uint64_t codes = 0;
    for (size_t i = 0; i < bits.levels; i++) {
        bits.counts[i] = be32(table + 4 * (i + 1));
        total += bits.counts[i];
        codes = (codes << 1) + bits.counts[i];
        if (codes > (UINT64_C(1) << (i + 1)))
            goto cleanup;
    }
    if (total != token_count)
        goto cleanup;

    int separator = read_symbol(&bits);
    if (separator < 0 || tokens[separator].length != 1 || tokens[separator].data[0] != '\n')
        goto cleanup;

    uint32_t stride = (uint32_t)(((uint64_t)records + header->checkpoint_count - 1) /
                                 header->checkpoint_count);
    uint32_t checkpoint = (record - first) / stride;
    bits.position = be32(table + HUFFMAN_TABLE_SIZE + (size_t)checkpoint * 4);
    if (bits.position >= bits.length)
        goto cleanup;
    uint32_t stop = first + records < entry_end ? first + records : entry_end;
    for (uint32_t i = first + checkpoint * stride; i < stop; i++) {
        size_t byte_start = *length;
        int symbol;
        while ((symbol = read_symbol(&bits)) >= 0 && symbol != separator) {
            if (i >= record && !append_token(entry, length, capacity, tokens[symbol]))
                goto cleanup;
        }
        /* The last record can end at the bitstream boundary without a delimiter. */
        if (symbol < 0 && (symbol != SYMBOL_END || i + 1 != first + records))
            goto cleanup;
        if (i >= record && visit && visit(i, byte_start, *length, context))
            goto cleanup;
    }
    result = stop == entry_end;

cleanup:
    free(tokens);
    return result;
}

static int read_entry(FILE *disc, uint32_t locator, char **entry, size_t *length,
                      oed_record_visitor visit, void *context)
{
    unsigned char offset[4];
    unsigned char bytes[ENTRY_HEADER_SIZE];
    *entry = NULL;
    *length = 0;
    if (!read_at(disc, DISC_ENTRY_OFFSET, offset, sizeof offset))
        return -1;
    uint32_t base = be32(offset);
    if (!read_at(disc, base, bytes, sizeof bytes) || be32(bytes) != UINT32_C(0x643287ab))
        return -1;

    /* The 32-bit seek base is passed at 1018:1a37–1a4a. 1020:2542 reads
       the entry header, and 1020:2146 selects the block for the locator. */
    struct entry_header header = {
        be32(bytes + 4), be32(bytes + 8), be32(bytes + 12), be32(bytes + 16),
        be32(bytes + 20), be32(bytes + 24)
    };
    uint32_t record, entry_end;
    if (!oed_entry_bounds(disc, locator, &record, &entry_end) || entry_end > header.record_count ||
        !header.records_per_block ||
        !header.checkpoint_count || !header.block_count ||
        header.block_size <= ENTRY_BLOCK_HEADER_SIZE + HUFFMAN_TABLE_SIZE ||
        header.block_size > UINT16_MAX)
        return -1;

    unsigned char *block = malloc(header.block_size);
    if (!block)
        return -1;
    size_t capacity = 0;
    uint32_t ordinal = record / header.records_per_block;
    int result = -1;
    while (ordinal < header.block_count) {
        uint64_t position = (uint64_t)base + header.first + (uint64_t)ordinal * header.block_size;
        if (!read_at(disc, position, block, header.block_size))
            break;
        uint32_t first = be32(block);
        uint32_t count = be32(block + 4);
        if (!count || first >= header.record_count || count > header.record_count - first)
            break;
        uint32_t end = first + count;
        if (record < first)
            break;
        if (record < end) {
            int status = decode_block(&header, block, record, entry_end, entry, length,
                                      &capacity, visit, context);
            if (status != 0) {
                result = status < 0 ? -1 : 0;
                break;
            }
            record = end;
        }
        ordinal++;
    }
    free(block);
    if (result < 0) {
        free(*entry);
        *entry = NULL;
        *length = 0;
    }
    return result;
}

int oed_read_entry(FILE *disc, uint32_t locator, char **entry, size_t *length)
{
    return read_entry(disc, locator, entry, length, NULL, NULL);
}

int oed_visit_entry_records(FILE *disc, uint32_t locator, oed_record_visitor visit, void *context)
{
    char *entry;
    size_t length;
    int result = read_entry(disc, locator, &entry, &length, visit, context);
    free(entry);
    return result;
}
