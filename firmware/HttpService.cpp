#include "HttpService.h"

#include "LogService.h"
#include "UsbLink.h"

String HttpService::lastErrorText;

bool HttpService::getJson(const char* tag, const HttpRequest& request, JsonDocument& doc) {
    lastErrorText = "";
    if (!UsbLink::isConnected()) {
        lastErrorText = "PC app not connected";
        LogService::failed(tag, "PC app not connected, skipping %s", request.url.c_str());
        return false;
    }

    LogService::info(tag, "%s %s (via PC)", request.method, request.url.c_str());
    if (request.body.length() > 0) LogService::info(tag, "Request body: %s", request.body.c_str());

    unsigned long startMs = millis();
    int code = 0;
    String payload;
    if (!UsbLink::httpRequest(request, code, payload)) {
        lastErrorText = "No answer from PC app";
        LogService::failed(tag, "No answer from PC app after %lu ms", millis() - startMs);
        return false;
    }

    if (code != HTTP_OK_CODE) {
        payload.trim();
        if (payload.length() > MAX_LOGGED_BODY_CHARS) payload = payload.substring(0, MAX_LOGGED_BODY_CHARS) + "...";
        lastErrorText = code > 0 ? "HTTP " + String(code) + describeCode(code) : payload;
        LogService::failed(tag, "%s after %lu ms%s%s", lastErrorText.c_str(), millis() - startMs,
                           code > 0 && payload.length() > 0 ? ", body: " : "", code > 0 ? payload.c_str() : "");
        return false;
    }

    LogService::info(tag, "HTTP %d in %lu ms, %u bytes", code, millis() - startMs, payload.length());
    DeserializationError error = request.filter
        ? deserializeJson(doc, payload, DeserializationOption::Filter(*request.filter))
        : deserializeJson(doc, payload);

    if (error) {
        lastErrorText = "JSON parse error: " + String(error.c_str());
        LogService::failed(tag, "JSON parse error: %s", error.c_str());
        return false;
    }
    return true;
}

String HttpService::describeCode(int code) {
    switch (code) {
        case 400: return " (Bad Request)";
        case 401: return " (Unauthorized)";
        case 402: return " (Payment Required)";
        case 403: return " (Forbidden)";
        case 404: return " (Not Found)";
        case 408: return " (Request Timeout)";
        case 429: return " (Too Many Requests)";
        case 500: return " (Internal Server Error)";
        case 502: return " (Bad Gateway)";
        case 503: return " (Service Unavailable)";
        case 504: return " (Gateway Timeout)";
        default:  return "";
    }
}
