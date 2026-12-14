#ifndef OED_DATA_H
#define OED_DATA_H

#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

struct oed_match {
    uint32_t row;
    uint32_t locator;
};

/* Return true from the visitor to stop at the current match. */
typedef int (*oed_match_visitor)(struct oed_match match, void *context);

/* Return 0 on success, including a scan with no matches, or -1 on a read or format error. */
int oed_find_headword(FILE *disc, const char *key, oed_match_visitor visit, void *context);

/* On success, the caller owns the returned tagged entry and frees it with free(). */
int oed_read_entry(FILE *disc, uint32_t locator, char **entry, size_t *length);

/* Visit each record of the containing entry with its half-open byte range in
   the same flattened text returned by oed_read_entry. Return nonzero to fail. */
typedef int (*oed_record_visitor)(uint32_t record, size_t byte_start, size_t byte_end,
                                  void *context);
int oed_visit_entry_records(FILE *disc, uint32_t locator, oed_record_visitor visit, void *context);

/* --- New API for extractor --- */

/* Row information passed to the row visitor. */
struct oed_row_info {
    uint64_t row;               /* Word List row number */
    const unsigned char *primary_key;   /* Primary key bytes (before 0x03) */
    size_t primary_key_len;     /* Length of primary key */
    const unsigned char *secondary_key; /* Secondary key bytes (after 0x03, may be NULL) */
    size_t secondary_key_len;   /* Length of secondary key */
    uint32_t locator_word1;     /* First 32-bit word of locator pair */
    uint32_t locator_word2;     /* Second 32-bit word of locator pair (used for entry lookup) */
    uint32_t entry_start;       /* Containing entry's start record (0 if unknown) */
    int is_interior;            /* 1 if locator_word2 falls inside an entry */
};

/* Row visitor callback. Return non-zero to stop enumeration. */
typedef int (*oed_row_visitor)(const struct oed_row_info *info, void *context);

/* Enumerate all rows in the Word List, calling visitor for each.
   Returns 0 on success, -1 on read/format error. */
int oed_enumerate_rows(FILE *disc, oed_row_visitor visit, void *context);

/* Resolve a locator to its containing entry's start and end records.
   Returns 1 on success with *first and *end set, 0 on failure. */
int oed_entry_bounds(FILE *disc, uint32_t locator, uint32_t *first, uint32_t *end);

#endif
