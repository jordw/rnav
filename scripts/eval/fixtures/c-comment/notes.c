/* notes.c — uses helper() indirectly via lib.h.
 * The helper symbol below is only mentioned in this comment.
 */

int notes_value(void) {
    return 42;  // not calling helper here
}
