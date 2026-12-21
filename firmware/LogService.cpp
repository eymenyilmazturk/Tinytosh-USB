#include "LogService.h"

#include <time.h>

#include "UsbLink.h"

void LogService::info(const char* tag, const char* fmt, ...) {
    va_list args;
    va_start(args, fmt);
    write(tag, nullptr, fmt, args);
    va_end(args);
}

void LogService::ok(const char* tag, const char* fmt, ...) {
    va_list args;
    va_start(args, fmt);
    write(tag, "OK", fmt, args);
    va_end(args);
}

void LogService::failed(const char* tag, const char* fmt, ...) {
    va_list args;
    va_start(args, fmt);
    write(tag, "FAILED", fmt, args);
    va_end(args);
}

void LogService::write(const char* tag, const char* level, const char* fmt, va_list args) {
    char stackBuffer[STACK_BUFFER_SIZE];
    char* message = stackBuffer;

    va_list copy;
    va_copy(copy, args);
    int length = vsnprintf(stackBuffer, sizeof(stackBuffer), fmt, copy);
    va_end(copy);
    if (length < 0) return;

    if ((size_t)length >= sizeof(stackBuffer)) {
        message = (char*)malloc(length + 1);
        if (!message) return;
        vsnprintf(message, length + 1, fmt, args);
    }

    String line = timestamp() + " " + tag + ": ";
    if (level) line += String(level) + ": ";
    line += message;

    if (message != stackBuffer) free(message);

    // One log entry is one line on the USB link
    line.replace('\n', ' ');
    line.replace('\r', ' ');
    UsbLink::sendLog(line);
}

String LogService::timestamp() {
    char buffer[16];
    time_t now = time(nullptr);

    if (now >= MIN_VALID_EPOCH) {
        struct tm timeinfo;
        localtime_r(&now, &timeinfo);
        strftime(buffer, sizeof(buffer), "%H:%M:%S", &timeinfo);
    } else {
        unsigned long ms = millis();
        snprintf(buffer, sizeof(buffer), "+%lu.%03lus", ms / 1000, ms % 1000);
    }
    return String(buffer);
}
