#ifndef HTTP_SERVICE_H
#define HTTP_SERVICE_H

#include <Arduino.h>
#include <ArduinoJson.h>

struct HttpRequest {
    static const int DEFAULT_TIMEOUT_MS = 5000;

    String url;
    const char* method = "GET";
    String body = "";
    const char* contentType = nullptr;
    const char* accept = nullptr;
    const char* referer = nullptr;
    const char* userAgent = nullptr;
    JsonDocument* filter = nullptr;
    int timeoutMs = DEFAULT_TIMEOUT_MS;

    explicit HttpRequest(const String& url) : url(url) {}
};

// Same interface as a regular HTTP client, but the PC app performs the request (see UsbLink).
class HttpService {
public:
    static bool getJson(const char* tag, const HttpRequest& request, JsonDocument& doc);
    static String lastError() { return lastErrorText; }
    static void clearLastError() { lastErrorText = ""; }

private:
    static const int HTTP_OK_CODE = 200;
    static const size_t MAX_LOGGED_BODY_CHARS = 200;

    static String lastErrorText;

    static String describeCode(int code);
};

#endif
