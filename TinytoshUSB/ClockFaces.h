#ifndef CLOCK_FACES_H
#define CLOCK_FACES_H

#include <Adafruit_SSD1306.h>

#include "structs.h"

// The clock themes other than the classic one
class ClockFaces {
public:
    // Returns false if the theme is the classic one, or unknown
    // `live` is false for previews, which must not start or move the flip animation
    static bool draw(Adafruit_SSD1306& display, const Config& config, const String& time, const String& date, bool live = true);

    // The flip clock is turning a card, so it has to be drawn as often as possible
    static bool isAnimating();

private:
    static void drawDigital(Adafruit_SSD1306& display, const String& time, const String& date, bool showDate);
    static void drawFlip(Adafruit_SSD1306& display, const String& time, const String& date, bool showDate);
    static void drawMac(Adafruit_SSD1306& display, const String& time, const String& date, bool showDate);

    static void renderCard(GFXcanvas1& card, const String& text, int size);
    static void drawFlipCard(Adafruit_SSD1306& display, int x, int y, int w, int h, int size, int index, const String& text);

    static const unsigned long FLIP_MS = 520;
    static const unsigned long FLIP_FORGET_MS = 3000;  // not drawn for this long: show the new time without turning
    static bool live;
    static String shown[2];
    static String from[2];
    static unsigned long flipStart[2];
    static unsigned long lastLiveDraw;

    static void drawSegmentDigit(Adafruit_SSD1306& display, int x, int y, int w, int h, int digit);
    static void printCentered(Adafruit_GFX& display, const String& text, int centerX, int y, int size, uint16_t color = SSD1306_WHITE);
};

#endif
