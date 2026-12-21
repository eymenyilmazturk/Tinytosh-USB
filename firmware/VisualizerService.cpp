#include "VisualizerService.h"

#include <math.h>
#include <mutex>

namespace {
    const int WIDTH = 128;
    const int HEIGHT = 64;
    const int MAX_LEVEL = 63;
    const int MAX_RING_BARS = 32;  // more would merge into a solid disc

    std::mutex frameMutex;
}

VisualizerService::Frame VisualizerService::latest;
volatile bool VisualizerService::fresh = false;

void VisualizerService::receive(const String& line) {
    const int header = 6;  // VIZ:nn
    int count = line.substring(4, header).toInt();
    if (count < 1 || count > MAX_BANDS || (int)line.length() != header + 2 * count + WAVE_SAMPLES) return;

    auto level = [&](int i) { return (uint8_t)constrain(line[header + i] - '0', 0, MAX_LEVEL); };

    std::lock_guard<std::mutex> lock(frameMutex);
    latest.count = count;
    for (int i = 0; i < count; i++) {
        latest.bands[i] = level(i);
        latest.peaks[i] = level(count + i);
    }
    for (int i = 0; i < WAVE_SAMPLES; i++) latest.wave[i] = level(2 * count + i);
    latest.receivedMs = millis();
    fresh = true;
}

bool VisualizerService::hasNewFrame() {
    return fresh;
}

int VisualizerService::barCount(const Config& config) {
    int bars = config.viz_bars <= 16 ? 16 : config.viz_bars <= 32 ? 32 : 64;
    return config.viz_style == "ring" ? min(bars, MAX_RING_BARS) : bars;
}

int VisualizerService::bandCount(const Config& config) {
    bool halved = config.viz_symmetric || config.viz_style == "ring";
    return halved ? barCount(config) / 2 : barCount(config);
}

int VisualizerService::bandFor(const Config& config, int bar, int bars) {
    if (!config.viz_symmetric) return bar;
    return bar < bars / 2 ? bars / 2 - 1 - bar : bar - bars / 2;  // bass in the middle
}

String VisualizerService::request(const Config& config) {
    return "VIZ_ON:" + String(bandCount(config)) + ":" + String(config.viz_sensitivity) + ":" +
           String(config.viz_smooth) + ":" + String(config.viz_auto_gain ? 1 : 0);
}

void VisualizerService::draw(Adafruit_SSD1306& display, const Config& config) {
    Frame frame;
    {
        std::lock_guard<std::mutex> lock(frameMutex);
        frame = latest;
        fresh = false;
    }

    // The PC may still send the layout from before a change, or the one of a preview
    int wanted = bandCount(config);
    if (frame.count > 0 && frame.count != wanted) {
        Frame received = frame;
        for (int i = 0; i < wanted; i++) {
            int source = i * received.count / wanted;
            frame.bands[i] = received.bands[source];
            frame.peaks[i] = received.peaks[source];
        }
        frame.count = wanted;
    }

    if (frame.count == 0 || millis() - frame.receivedMs > FRAME_TIMEOUT_MS) {
        frame = Frame();
        memset(frame.wave, 32, sizeof(frame.wave));
    }

    display.clearDisplay();
    if (config.viz_style == "mirror") drawBars(display, config, frame, true);
    else if (config.viz_style == "wave") drawWave(display, config, frame);
    else if (config.viz_style == "ring") drawRing(display, config, frame);
    else if (config.viz_style == "dots") drawDots(display, config, frame);
    else if (config.viz_style == "scope") drawScope(display, frame);
    else drawBars(display, config, frame, false);
}

void VisualizerService::drawBars(Adafruit_SSD1306& display, const Config& config, const Frame& frame, bool mirrored) {
    const int bars = barCount(config);
    const int pitch = WIDTH / bars;
    const int width = pitch > 4 ? pitch - 2 : pitch - 1;
    const int left = (pitch - width) / 2;

    for (int i = 0; i < bars; i++) {
        int band = bandFor(config, i, bars);
        int x = i * pitch + left;

        if (mirrored) {
            int half = 1 + frame.bands[band] * 31 / MAX_LEVEL;
            display.fillRect(x, HEIGHT / 2 - half, width, half * 2, SSD1306_WHITE);
            int peak = 1 + frame.peaks[band] * 31 / MAX_LEVEL;
            if (config.viz_peaks && peak > half + 1) {
                display.drawFastHLine(x, HEIGHT / 2 - peak, width, SSD1306_WHITE);
                display.drawFastHLine(x, HEIGHT / 2 + peak - 1, width, SSD1306_WHITE);
            }
            continue;
        }

        int room = config.viz_peaks ? HEIGHT - 3 : HEIGHT - 1;
        int height = 1 + frame.bands[band] * room / MAX_LEVEL;
        display.fillRect(x, HEIGHT - height, width, height, SSD1306_WHITE);
        if (config.viz_peaks && frame.peaks[band] > 1) {
            int peak = 1 + frame.peaks[band] * room / MAX_LEVEL;
            display.drawFastHLine(x, HEIGHT - peak - 2, width, SSD1306_WHITE);
        }
    }
}

void VisualizerService::drawWave(Adafruit_SSD1306& display, const Config& config, const Frame& frame) {
    const int bars = barCount(config);

    // Smoothly joins the bands into one outline, fading out at both ends
    auto outline = [&](const uint8_t* levels, int x) {
        float position = (float)x * (bars - 1) / (WIDTH - 1);
        int i = min((int)position, bars - 1);
        int j = min(i + 1, bars - 1);
        float t = (1 - cosf((position - i) * PI)) / 2;
        float level = levels[bandFor(config, i, bars)] * (1 - t) + levels[bandFor(config, j, bars)] * t;
        float edge = min(1.0f, min(x, WIDTH - 1 - x) / 8.0f);
        return HEIGHT - 2 - (int)(level * edge * (HEIGHT - 4) / MAX_LEVEL);
    };

    int previous = outline(frame.bands, 0);
    for (int x = 0; x < WIDTH; x++) {
        int y = outline(frame.bands, x);
        for (int fill = y + 3; fill < HEIGHT; fill++) {
            if ((x + fill) % 2 == 0) display.drawPixel(x, fill, SSD1306_WHITE);
        }
        int top = min(y, previous);
        display.drawFastVLine(x, top, abs(y - previous) + 2, SSD1306_WHITE);
        previous = y;

        if (config.viz_peaks && x % 3 == 0) {
            int peak = outline(frame.peaks, x);
            if (peak < y - 2) display.drawPixel(x, peak, SSD1306_WHITE);
        }
    }
}

void VisualizerService::drawRing(Adafruit_SSD1306& display, const Config& config, const Frame& frame) {
    const int bars = barCount(config);
    const int cx = WIDTH / 2;
    const int cy = HEIGHT / 2;
    const float outer = HEIGHT / 2 - 1;

    int bassBands = max(1, frame.count / 8);
    float bass = 0;
    for (int i = 0; i < bassBands; i++) bass += frame.bands[i];
    bass /= bassBands * MAX_LEVEL;

    const float inner = outer * (0.42f + 0.08f * bass);
    display.drawCircle(cx, cy, (int)inner - 3, SSD1306_WHITE);

    for (int i = 0; i < bars; i++) {
        int band = i < bars / 2 ? i : bars - 1 - i;
        float angle = -PI / 2 + 2 * PI * (i + 0.5f) / bars;
        float c = cosf(angle), s = sinf(angle);
        float end = inner + 1 + frame.bands[band] * (outer - inner - 1) / MAX_LEVEL;
        display.drawLine(lroundf(cx + c * inner), lroundf(cy + s * inner), lroundf(cx + c * end), lroundf(cy + s * end), SSD1306_WHITE);

        float peak = inner + 1 + frame.peaks[band] * (outer - inner - 1) / MAX_LEVEL;
        if (config.viz_peaks && peak > end + 2) display.drawPixel(lroundf(cx + c * peak), lroundf(cy + s * peak), SSD1306_WHITE);
    }
}

void VisualizerService::drawDots(Adafruit_SSD1306& display, const Config& config, const Frame& frame) {
    const int columns = barCount(config);
    const int pitch = WIDTH / columns;
    const int rows = HEIGHT / pitch;
    const int size = max(1, pitch - 1);

    for (int i = 0; i < columns; i++) {
        int band = bandFor(config, i, columns);
        int lit = (frame.bands[band] * rows + MAX_LEVEL / 2) / MAX_LEVEL;
        int peak = config.viz_peaks && frame.peaks[band] > 1 ? min(rows - 1, frame.peaks[band] * rows / MAX_LEVEL) : -1;
        for (int row = 0; row < rows; row++) {
            int x = i * pitch, y = HEIGHT - (row + 1) * pitch;
            if (row < lit || row == peak) {
                if (size > 4) display.fillRoundRect(x, y, size, size, 2, SSD1306_WHITE);
                else display.fillRect(x, y, size, size, SSD1306_WHITE);
            } else if (pitch > 2) {
                display.drawPixel(x + size / 2, y + size / 2, SSD1306_WHITE);  // unlit dot
            }
        }
    }
}

void VisualizerService::drawScope(Adafruit_SSD1306& display, const Frame& frame) {
    int previous = HEIGHT / 2;
    for (int x = 0; x < WIDTH; x++) {
        float edge = powf(sinf(PI * x / (WIDTH - 1)), 0.6f);
        int y = HEIGHT / 2 - (int)lroundf((frame.wave[x] - 32) * edge * 30 / 32);
        display.drawFastVLine(x, min(y, previous), abs(y - previous) + 2, SSD1306_WHITE);
        previous = y;
    }
}
