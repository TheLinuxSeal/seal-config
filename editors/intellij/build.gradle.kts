import org.jetbrains.intellij.platform.gradle.TestFrameworkType

plugins {
    java
    id("org.jetbrains.intellij.platform") version "2.20.1"
}

group = "io.github.thelinuxseal"
version = "0.5.0"

repositories {
    mavenCentral()
    intellijPlatform { defaultRepositories() }
}

dependencies {
    intellijPlatform {
        // -PlocalIde=/path/to/idea uses an installed IDE instead of downloading one.
        val localIde = providers.gradleProperty("localIde")
        if (localIde.isPresent) local(localIde.get()) else intellijIdea("2026.3.2")
        bundledPlugin("org.jetbrains.plugins.textmate")
        testFramework(TestFrameworkType.Platform)
    }
    testImplementation("junit:junit:4.13.2")
}

java {
    toolchain { languageVersion = JavaLanguageVersion.of(25) }
}

intellijPlatform {
    buildSearchableOptions = false
    pluginConfiguration {
        ideaVersion {
            sinceBuild = "263"
            untilBuild = provider { null }
        }
    }
}

tasks {
    // The highlighting is shared with the VS Code extension.
    withType<org.jetbrains.intellij.platform.gradle.tasks.PrepareSandboxTask> {
        from("../vscode") {
            include("package.json", "language-configuration.json", "syntaxes/**")
            into("${rootProject.name}/textmate")
        }
    }
    withType<JavaCompile> {
        options.compilerArgs.addAll(listOf("-Xlint:all,-processing,-classfile,-serial", "-Werror"))
    }
    test {
        // The compiler from this repository; build it with `cargo build` first.
        systemProperty("sealconf.test.path", file("../../target/debug/sealconf").path)
    }
}
