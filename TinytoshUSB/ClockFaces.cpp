#include "ClockFaces.h"

#include <Fonts/Picopixel.h>

bool ClockFaces::live = true;
String ClockFaces::shown[2];
String ClockFaces::from[2];
unsigned long ClockFaces::flipStart[2] = {0, 0};
unsigned long ClockFaces::lastLiveDraw = 0;

bool ClockFaces::draw(Adafruit_SSD1306& display, const Config& config, const String& time, const String& date, bool liveDraw) {
    if (time.length() != 5) return false;
    live = liveDraw;

    void (*face)(Adafruit_SSD1306&, const String&, const String&, bool) = nullptr;
    if (config.clock_theme == "digital") face = drawDigital;
    else if (config.clock_theme == "flip") face = drawFlip;
    else if (config.clock_theme == "mac") face = drawMac;
    if (face == nullptr) return false;

    display.clearDisplay();
    display.setFont();
    display.setTextWrap(false);
    face(display, time, date, config.date_display);
    display.setTextColor(SSD1306_WHITE);
    display.setTextSize(1);
    return true;
}

// The built-in font is 6x8 per character, with an empty last column
void ClockFaces::printCentered(Adafruit_GFX& display, const String& text, int centerX, int y, int size, uint16_t color) {
    display.setTextSize(size);
    display.setTextColor(color);
    display.setCursor(centerX - ((int)text.length() * 6 - 1) * size / 2, y);
    display.print(text);
}

void ClockFaces::drawSegmentDigit(Adafruit_SSD1306& display, int x, int y, int w, int h, int digit) {
    // Bits a to g: top, top right, bottom right, bottom, bottom left, top left, middle
    static const uint8_t SEGMENTS[10] = {0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F};
    const int thickness = 5;
    const int middle = y + h / 2;
    uint8_t lit = SEGMENTS[digit];

    // Segments taper towards their ends, like on a real seven-segment display
    auto horizontal = [&](int top) {
        for (int i = 0; i < thickness; i++) {
            int inset = 1 + abs(i - thickness / 2);
            display.drawFastHLine(x + inset, top + i, w - 2 * inset, SSD1306_WHITE);
        }
    };
    auto vertical = [&](int left, int top, int bottom) {
        for (int i = 0; i < thickness; i++) {
            int inset = 1 + abs(i - thickness / 2);
            display.drawFastVLine(left + i, top + inset, bottom - top - 2 * inset, SSD1306_WHITE);
        }
    };

    if (lit & 0x01) horizontal(y);
    if (lit & 0x40) horizontal(middle - thickness / 2);
    if (lit & 0x08) horizontal(y + h - thickness);
    if (lit & 0x20) vertical(x, y + 1, middle);
    if (lit & 0x02) vertical(x + w - thickness, y + 1, middle);
    if (lit & 0x10) vertical(x, middle + 1, y + h - 1);
    if (lit & 0x04) vertical(x + w - thickness, middle + 1, y + h - 1);
}

void ClockFaces::drawDigital(Adafruit_SSD1306& display, const String& time, const String& date, bool showDate) {
    const int w = 24;
    const int h = showDate ? 43 : 53;
    const int y = showDate ? 2 : 5;
    const int x[5] = {2, 30, 0, 74, 102};

    for (int i = 0; i < 5; i++) {
        if (i != 2 && isDigit(time[i])) drawSegmentDigit(display, x[i], y, w, h, time[i] - '0');
    }
    display.fillRect(62, y + h / 3 - 2, 4, 4, SSD1306_WHITE);
    display.fillRect(62, y + h * 2 / 3 - 1, 4, 4, SSD1306_WHITE);

    if (showDate) printCentered(display, date, 64, 54, 1);
}

bool ClockFaces::isAnimating() {
    unsigned long now = millis();
    if (now - lastLiveDraw > FLIP_FORGET_MS) return false;
    for (int i = 0; i < 2; i++) {
        if (flipStart[i] != 0 && now - flipStart[i] < FLIP_MS) return true;
    }
    return false;
}

// One card, white with the number cut out, drawn off screen so it can be folded
void ClockFaces::renderCard(GFXcanvas1& card, const String& text, int size) {
    card.fillScreen(0);
    card.fillRoundRect(0, 0, card.width(), card.height(), 5, 1);
    card.setFont();
    card.setTextWrap(false);
    printCentered(card, text, card.width() / 2 + 1, card.height() / 2 - 7 * size / 2, size, 0);
}

// Like a real split-flap clock: the top half of the old card falls towards the fold, then the
// bottom half of the new one opens downwards over the old bottom half
void ClockFaces::drawFlipCard(Adafruit_SSD1306& display, int x, int y, int w, int h, int size, int index, const String& text) {
    const int middle = h / 2;
    unsigned long now = millis();

    if (live) {
        if (now - lastLiveDraw > FLIP_FORGET_MS || shown[index].length() == 0) {
            shown[index] = text;
            flipStart[index] = 0;
        } else if (text != shown[index] && (flipStart[index] == 0 || now - flipStart[index] >= FLIP_MS)) {
            from[index] = shown[index];
            shown[index] = text;
            flipStart[index] = now;
            if (flipStart[index] == 0) flipStart[index] = 1;
        }
    }
    bool turning = live && flipStart[index] != 0 && now - flipStart[index] < FLIP_MS;

    if (!turning) {
        display.fillRoundRect(x, y, w, h, 5, SSD1306_WHITE);
        printCentered(display, text, x + w / 2 + 1, y + middle - 7 * size / 2, size, SSD1306_BLACK);
    } else {
        GFXcanvas1 oldView(w, h), newView(w, h);
        renderCard(oldView, from[index], size);
        renderCard(newView, text, size);

        // Eased, so the leaf speeds up as it falls like a real one
        float p = (float)(now - flipStart[index]) / FLIP_MS;
        p = p * p * (3 - 2 * p);
        int bottomHeight = h - middle;
        for (int row = 0; row < h; row++) {
            GFXcanvas1* source;
            int sourceRow = row;
            bool edge = false;
            if (row < middle) {
                // The new top is already behind the falling leaf
                source = &newView;
                if (p < 0.5f) {
                    int leaf = (int)(middle * (1 - p * 2) + 0.5f);
                    int top = middle - leaf;
                    if (row >= top) {
                        source = &oldView;
                        sourceRow = (row - top) * middle / max(leaf, 1);
                    }
                    edge = leaf > 0 && row == top - 1;
                }
            } else {
                source = &oldView;
                if (p >= 0.5f) {
                    int leaf = (int)(bottomHeight * (p - 0.5f) * 2 + 0.5f);
                    if (row < middle + leaf) {
                        source = &newView;
                        sourceRow = middle + (row - middle) * bottomHeight / max(leaf, 1);
                    }
                    edge = leaf < bottomHeight && row == middle + leaf;
                }
            }
            for (int col = 0; col < w; col++) {
                bool on = source->getPixel(col, sourceRow) && !(edge && col > 1 && col < w - 2);
                display.drawPixel(x + col, y + row, on ? SSD1306_WHITE : SSD1306_BLACK);
            }
        }
    }

    // The fold between the two leaves, with the hinges at its ends
    display.drawFastHLine(x, y + middle, w, SSD1306_BLACK);
    display.fillRect(x, y + middle - 3, 2, 7, SSD1306_BLACK);
    display.fillRect(x + w - 2, y + middle - 3, 2, 7, SSD1306_BLACK);
}

void ClockFaces::drawFlip(Adafruit_SSD1306& display, const String& time, const String& date, bool showDate) {
    const int w = 59;
    const int h = showDate ? 46 : 58;
    const int y = showDate ? 1 : 3;
    const int x[2] = {2, 67};
    const String parts[2] = {time.substring(0, 2), time.substring(3)};

    for (int i = 0; i < 2; i++) drawFlipCard(display, x[i], y, w, h, 4, i, parts[i]);
    if (live) lastLiveDraw = millis();

    if (showDate) printCentered(display, date, 64, 54, 1);
}

void ClockFaces::drawMac(Adafruit_SSD1306& display, const String& time, const String& date, bool showDate) {
    // Window with a striped title bar and a close box
    display.drawRect(0, 0, 127, 63, SSD1306_WHITE);
    display.drawFastVLine(127, 2, 62, SSD1306_WHITE);
    display.drawFastHLine(2, 63, 126, SSD1306_WHITE);
    display.drawFastHLine(0, 12, 127, SSD1306_WHITE);
    for (int y = 2; y <= 10; y += 2) display.drawFastHLine(2, y, 123, SSD1306_WHITE);
    display.fillRect(6, 1, 11, 11, SSD1306_BLACK);
    display.drawRect(7, 2, 9, 9, SSD1306_WHITE);
    display.fillRect(36, 1, 55, 11, SSD1306_BLACK);
    printCentered(display, "Tinytosh", 64, 3, 1);

    // The happy Mac
    const int x = 5, y = 19;
    display.drawRoundRect(x, y, 24, 31, 3, SSD1306_WHITE);
    display.drawRoundRect(x + 3, y + 3, 18, 15, 2, SSD1306_WHITE);
    display.drawFastVLine(x + 8, y + 6, 3, SSD1306_WHITE);
    display.drawFastVLine(x + 15, y + 6, 3, SSD1306_WHITE);
    display.drawFastVLine(x + 12, y + 6, 5, SSD1306_WHITE);
    display.drawPixel(x + 11, y + 10, SSD1306_WHITE);
    display.drawPixel(x + 8, y + 12, SSD1306_WHITE);
    display.drawFastHLine(x + 9, y + 13, 6, SSD1306_WHITE);
    display.drawPixel(x + 15, y + 12, SSD1306_WHITE);
    display.drawFastHLine(x + 12, y + 23, 8, SSD1306_WHITE);
    display.drawRect(x + 2, y + 31, 20, 5, SSD1306_WHITE);

    printCentered(display, time, 79, showDate ? 20 : 27, 3);
    if (showDate) {
        // "Sunday, Dec 20" is as wide as the space next to the Mac
        printCentered(display, date.length() > 15 ? date.substring(0, 3) + date.substring(date.indexOf(',')) : date, 79, 49, 1);
    }
}
