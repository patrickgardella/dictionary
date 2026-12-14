#include "oed_data.h"

#include <errno.h>
#include <inttypes.h>
#include <stdlib.h>
#include <string.h>

struct lookup {
    unsigned long occurrence;
    unsigned long found;
    struct oed_match selected;
    int list;
    int output_error;
};

static int report_match(struct oed_match match, void *context)
{
    struct lookup *lookup = context;
    lookup->found++;
    if (lookup->list) {
        lookup->output_error =
            printf("%lu\t%" PRIu32 "\t0x%08" PRIx32 "\n",
                   lookup->found, match.row, match.locator) < 0;
        return lookup->output_error;
    }
    if (lookup->found != lookup->occurrence)
        return 0;
    lookup->selected = match;
    return 1;
}

static char *make_key(const char *word)
{
    if (!*word)
        return NULL;
    char *key = malloc(strlen(word) + 1);
    if (!key)
        return NULL;
    size_t i = 0;
    for (; word[i]; i++) {
        unsigned char c = (unsigned char)word[i];
        if (c < ' ' || c > '~') {
            free(key);
            return NULL;
        }
        key[i] = c >= 'a' && c <= 'z' ? (char)(c - 'a' + 'A') : (char)c;
    }
    key[i] = '\0';
    return key;
}

int main(int argc, char **argv)
{
    if (argc < 3 || argc > 4) {
        fprintf(stderr, "Usage: %s OED2.DAT HEADWORD [OCCURRENCE]\n"
                        "       %s OED2.DAT --list HEADWORD\n", argv[0], argv[0]);
        return 2;
    }
    struct lookup lookup = {.occurrence = 1};
    const char *word = argv[2];
    if (!strcmp(word, "--list")) {
        if (argc != 4) {
            fprintf(stderr, "Supply a headword after --list.\n");
            return 2;
        }
        word = argv[3];
        lookup.list = 1;
    } else if (argc == 4) {
        char *end;
        errno = 0;
        lookup.occurrence = strtoul(argv[3], &end, 10);
        if (errno || *end || !lookup.occurrence || argv[3][0] < '0' || argv[3][0] > '9') {
            fprintf(stderr, "Occurrence must be a positive integer.\n");
            return 2;
        }
    }

    char *key = make_key(word);
    if (!key) {
        fprintf(stderr, "Could not prepare a nonempty printable ASCII headword.\n");
        return 2;
    }
    FILE *disc = fopen(argv[1], "rb");
    if (!disc) {
        perror(argv[1]);
        free(key);
        return 2;
    }

    int result = 2;
    if (oed_find_headword(disc, key, report_match, &lookup) < 0 || lookup.output_error) {
        fprintf(stderr, "Could not scan the Word List.\n");
    } else if (lookup.found < lookup.occurrence) {
        fprintf(stderr, "Headword occurrence not found.\n");
        result = 1;
    } else if (lookup.list) {
        result = fflush(stdout) == 0 ? 0 : 2;
    } else {
        char *entry;
        size_t length;
        if (oed_read_entry(disc, lookup.selected.locator, &entry, &length) < 0) {
            fprintf(stderr, "Could not decode the tagged entry at locator 0x%08" PRIx32 ".\n",
                    lookup.selected.locator);
        } else {
            if (fwrite(entry, 1, length, stdout) == length &&
                putchar('\n') != EOF && fflush(stdout) == 0)
                result = 0;
            free(entry);
        }
    }
    fclose(disc);
    free(key);
    return result;
}
