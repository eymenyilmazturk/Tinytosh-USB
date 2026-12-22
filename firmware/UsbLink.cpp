#include "UsbLink.h"

#include <ArduinoJson.h>
#include <deque>
#include <esp_mac.h>
#include <mbedtls/base64.h>
#include <mutex>
#include <sys/time.h>

#include "LogService.h"
#include "VisualizerService.h"

namespace {
    std::mutex queueMutex;
    std::deque<String> messages;

    std::mutex requestMutex;    // one HTTP request at a time
    std::mutex responseMutex;   // guards the fields below
    SemaphoreHandle_t responseReady = nullptr;
    uint32_t pendingId = 0;     // 0 = nobody is waiting
    int responseCode = 0;
    String responseBody;

    volatile unsigned long lastRxMs = 0;
    volatile bool everReceived = false;
    volatile int offsetMin = 0;
}

void UsbLink::begin() {
    Serial.setRxBufferSize(RX_BUFFER_SIZE);
    Serial.setTxBufferSize(TX_BUFFER_SIZE);
    Serial.begin(115200);
    Serial.setTxTimeoutMs(100);

    responseReady = xSemaphoreCreateBinary();
    xTaskCreate(readerTask, "UsbReader", 4096, nullptr, 5, nullptr);
}

String UsbLink::deviceId() {
    uint8_t mac[6] = {};
    esp_read_mac(mac, ESP_MAC_WIFI_STA);
    char id[20];
    snprintf(id, sizeof(id), "tinytosh-%02x%02x", mac[4], mac[5]);
    return String(id);
}

bool UsbLink::isConnected() {
    return everReceived && millis() - lastRxMs < LINK_TIMEOUT_MS;
}

void UsbLink::send(const String& line) {
    // One write call: the driver holds its lock for the whole buffer, so lines never interleave
    String out = line + "\n";
    Serial.write((const uint8_t*)out.c_str(), out.length());
}

void UsbLink::sendLog(const String& line) {
    // Logs are dropped rather than blocking the device when nobody reads the port
    if (Serial.availableForWrite() > (int)line.length() + 1) send(line);
}

bool UsbLink::sendPicture(const String& prefix, const uint8_t* buffer, size_t size) {
    static unsigned char encoded[1400];  // only the main loop sends pictures
    size_t length = 0;
    if (mbedtls_base64_encode(encoded, sizeof(encoded), &length, buffer, size) != 0) return false;
    if (Serial.availableForWrite() < (int)(prefix.length() + length + 1)) return false;
    send(prefix + (const char*)encoded);
    return true;
}

bool UsbLink::nextMessage(String& message) {
    std::lock_guard<std::mutex> lock(queueMutex);
    if (messages.empty()) return false;
    message = messages.front();
    messages.pop_front();
    return true;
}

void UsbLink::readerTask(void* parameter) {
    String line;
    bool overflow = false;

    for (;;) {
        uint8_t buffer[256];
        int available = Serial.available();
        if (available <= 0) {
            vTaskDelay(pdMS_TO_TICKS(5));
            continue;
        }

        size_t count = Serial.read(buffer, min<size_t>(available, sizeof(buffer)));
        size_t start = 0;
        for (size_t i = 0; i < count; i++) {
            if (buffer[i] != '\n') continue;
            if (!overflow) line.concat((const char*)buffer + start, i - start);
            if (!overflow && line.length() > 0) handleLine(line);
            line = "";
            overflow = false;
            start = i + 1;
        }

        if (!overflow && start < count) {
            if (line.length() + count - start > MAX_LINE_CHARS) {
                line = "";
                overflow = true;
            } else {
                line.concat((const char*)buffer + start, count - start);
            }
        }
    }
}

void UsbLink::handleLine(String& line) {
    if (line.endsWith("\r")) line.remove(line.length() - 1);
    if (line.length() == 0) return;

    lastRxMs = millis();
    everReceived = true;

    if (line == "PING") {
        send("PONG:" + String(PROTOCOL_VERSION) + ":" + deviceId() + ":" + FIRMWARE_VERSION);
    } else if (line.startsWith("TIME:")) {
        handleTime(line);
    } else if (line.startsWith("VIZ:")) {
        VisualizerService::receive(line);
    } else if (line.startsWith("HTTP_RES:")) {
        handleHttpResponse(line);
    } else {
        // The rest touches the app state, so the main loop handles it. While it is busy with a full
        // sync, stats are the only thing that piles up and only the newest ones matter.
        std::lock_guard<std::mutex> lock(queueMutex);
        size_t limit = line.startsWith("{") ? MAX_QUEUED_STATS : MAX_QUEUED_MESSAGES;
        if (messages.size() < limit) messages.push_back(line);
    }
}

void UsbLink::handleTime(const String& line) {
    int separator = line.indexOf(':', 5);
    time_t epoch = (time_t)strtoll(line.c_str() + 5, nullptr, 10);
    if (epoch < MIN_VALID_EPOCH) return;

    struct timeval tv = {.tv_sec = epoch, .tv_usec = 0};
    settimeofday(&tv, nullptr);
    if (separator > 0) offsetMin = line.substring(separator + 1).toInt();
}

void UsbLink::handleHttpResponse(const String& line) {
    int idStart = 9;
    int codeStart = line.indexOf(':', idStart) + 1;
    int lengthStart = codeStart > 0 ? line.indexOf(':', codeStart) + 1 : 0;
    int bodyStart = lengthStart > 0 ? line.indexOf(':', lengthStart) + 1 : 0;
    if (bodyStart <= 0) return;

    uint32_t id = strtoul(line.c_str() + idStart, nullptr, 10);
    int code = atoi(line.c_str() + codeStart);
    size_t length = strtoul(line.c_str() + lengthStart, nullptr, 10);

    std::lock_guard<std::mutex> lock(responseMutex);
    if (id == 0 || id != pendingId) return;  // late answer to a request that already timed out

    pendingId = 0;
    if (line.length() - bodyStart == length) {
        responseCode = code;
        responseBody = line.substring(bodyStart);
    } else {
        responseCode = 0;
        responseBody = "Incomplete data over USB";
    }
    xSemaphoreGive(responseReady);
}

bool UsbLink::httpRequest(const HttpRequest& request, int& code, String& body) {
    static uint32_t nextId = 1;
    std::lock_guard<std::mutex> requestLock(requestMutex);

    uint32_t id = nextId++;
    if (nextId == 0) nextId = 1;

    JsonDocument doc;
    doc["id"] = id;
    doc["method"] = request.method;
    doc["url"] = request.url;
    doc["timeout_ms"] = request.timeoutMs;
    if (request.body.length() > 0) doc["body"] = request.body;
    if (request.contentType) doc["headers"]["Content-Type"] = request.contentType;
    if (request.accept) doc["headers"]["Accept"] = request.accept;
    if (request.referer) doc["headers"]["Referer"] = request.referer;
    if (request.userAgent) doc["headers"]["User-Agent"] = request.userAgent;
    if (request.filter) doc["filter"] = *request.filter;

    String line = "HTTP_REQ:";
    {
        String json;
        serializeJson(doc, json);
        line += json;
    }

    xSemaphoreTake(responseReady, 0);
    {
        std::lock_guard<std::mutex> lock(responseMutex);
        pendingId = id;
        responseBody = "";
    }
    send(line);

    bool answered = xSemaphoreTake(responseReady, pdMS_TO_TICKS(request.timeoutMs + RESPONSE_GRACE_MS)) == pdTRUE;

    std::lock_guard<std::mutex> lock(responseMutex);
    pendingId = 0;
    if (!answered) return false;
    code = responseCode;
    body = responseBody;
    responseBody = "";
    return true;
}

bool UsbLink::waitForTime(unsigned long timeoutMs) {
    unsigned long startMs = millis();
    if (time(nullptr) < MIN_VALID_EPOCH) send("TIME_REQ");
    while (time(nullptr) < MIN_VALID_EPOCH) {
        if (millis() - startMs > timeoutMs) return false;
        delay(20);
    }
    return true;
}

int UsbLink::utcOffsetMin() {
    return offsetMin;
}
