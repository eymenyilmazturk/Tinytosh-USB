#ifndef LOG_SERVICE_H
#define LOG_SERVICE_H

#include <Arduino.h>
#include <stdarg.h>

class LogService {
public:
    static void info(const char* tag, const char* fmt, ...) __attribute__((format(printf, 2, 3)));
    static void ok(const char* tag, const char* fmt, ...) __attribute__((format(printf, 2, 3)));
    static void failed(const char* tag, const char* fmt, ...) __attribute__((format(printf, 2, 3)));

private:
    static const size_t STACK_BUFFER_SIZE = 256;
    static const time_t MIN_VALID_EPOCH = 1672531200;

    static void write(const char* tag, const char* level, const char* fmt, va_list args);
    static String timestamp();
};

#endif
