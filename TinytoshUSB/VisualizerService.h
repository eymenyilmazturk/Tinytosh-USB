#ifndef VISUALIZER_SERVICE_H
#define VISUALIZER_SERVICE_H

#include <Adafruit_SSD1306.h>

#include "structs.h"

// Music visualizer. The PC listens to what is playing and sends the analysed levels, this draws them.
// The six styles come from Tini, a desktop visualizer.
//
// One frame is VIZ:<band count, 2 digits><bands><peaks><128 wave samples>, each value being one
// character from '0' (0) to 'o' (63).
class VisualizerService {
public:
    static const int MAX_BANDS = 64;
    static const int WAVE_SAMPLES = 128;

    // Called from the USB reader task. Only the newest frame is kept, so drawing never lags behind.
    static void receive(const String& line);
    static bool hasNewFrame();

    // What the PC has to send for these settings
    static int bandCount(const Config& config);
    static String request(const Config& config);

    static void draw(Adafruit_SSD1306& display, const Config& config);

private:
    static const unsigned long FRAME_TIMEOUT_MS = 1000;

    struct Frame {
        int count = 0;
        uint8_t bands[MAX_BANDS] = {};
        uint8_t peaks[MAX_BANDS] = {};
        uint8_t wave[WAVE_SAMPLES] = {};
        unsigned long receivedMs = 0;
    };

    static int barCount(const Config& config);
    static int bandFor(const Config& config, int bar, int bars);

    static void drawBars(Adafruit_SSD1306& display, const Config& config, const Frame& frame, bool mirrored);
    static void drawWave(Adafruit_SSD1306& display, const Config& config, const Frame& frame);
    static void drawRing(Adafruit_SSD1306& display, const Config& config, const Frame& frame);
    static void drawDots(Adafruit_SSD1306& display, const Config& config, const Frame& frame);
    static void drawScope(Adafruit_SSD1306& display, const Frame& frame);

    static Frame latest;
    static volatile bool fresh;
};

#endif
