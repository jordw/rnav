#include "color.h"

int color_code(enum Color c) {
    switch (c) {
        case RED: return 1;
        case GREEN: return 2;
        case BLUE: return 3;
    }
    return 0;
}
