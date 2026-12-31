// Copyright (c) 2026 TheLinuxSeal
// SPDX-License-Identifier: MIT (the full text is in Config.java)

package sealconf;

/** A compiled file that is not valid, or a value that is missing or does not fit. */
public final class ConfigException extends RuntimeException {
    private static final long serialVersionUID = 1L;

    ConfigException(String message) {
        super(message);
    }
}
