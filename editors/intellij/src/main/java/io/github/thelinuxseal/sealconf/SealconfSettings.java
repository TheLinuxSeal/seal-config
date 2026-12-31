package io.github.thelinuxseal.sealconf;

import com.intellij.ide.util.PropertiesComponent;
import com.intellij.openapi.project.Project;

/**
 * The settings. None of them are stored in files that are shared with a project, so
 * opening somebody else's project cannot choose which program runs.
 */
final class SealconfSettings {
    private static final String PATH = "sealconf.path";
    private static final String TEMPLATE = "sealconf.template";

    private SealconfSettings() {}

    /** The program to run: a name to look up in PATH, or a full path. */
    static String path() {
        return PropertiesComponent.getInstance().getValue(PATH, "sealconf");
    }

    static void setPath(String path) {
        PropertiesComponent.getInstance().setValue(PATH, path.isBlank() ? null : path.strip());
    }

    /** The template for configs that have none of their own, or an empty string. */
    static String template(Project project) {
        return PropertiesComponent.getInstance(project).getValue(TEMPLATE, "");
    }

    static void setTemplate(Project project, String template) {
        PropertiesComponent.getInstance(project).setValue(TEMPLATE, template.strip(), "");
    }
}
