package io.github.thelinuxseal.sealconf;

import com.intellij.execution.configurations.GeneralCommandLine;
import com.intellij.execution.configurations.PathEnvironmentVariableUtil;
import com.intellij.notification.Notification;
import com.intellij.notification.NotificationAction;
import com.intellij.notification.NotificationType;
import com.intellij.openapi.options.ShowSettingsUtil;
import com.intellij.openapi.project.Project;
import com.intellij.openapi.util.Key;
import com.intellij.openapi.vfs.VirtualFile;
import com.intellij.platform.lsp.api.LspIntegrationProvider;
import com.intellij.platform.lsp.api.ProjectWideLspClientDescriptor;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Map;

/** Starts {@code sealconf lsp} when a template or config is opened. */
public final class SealconfLsp implements LspIntegrationProvider {
    private static final Key<Boolean> WARNED = Key.create("sealconf.warned");

    @Override
    public void fileOpened(Project project, VirtualFile file, LspClientStarter starter) {
        if (!isSupported(file)) {
            return;
        }
        if (programExists()) {
            starter.ensureClientStarted(new Descriptor(project));
        } else if (project.getUserData(WARNED) == null) {
            project.putUserData(WARNED, true);
            warn(project);
        }
    }

    private static boolean isSupported(VirtualFile file) {
        String extension = file.getExtension();
        return "slcf".equals(extension) || "slcft".equals(extension);
    }

    private static boolean programExists() {
        String program = SealconfSettings.path();
        if (Path.of(program).isAbsolute()) {
            return Files.isExecutable(Path.of(program));
        }
        return PathEnvironmentVariableUtil.findFirst(program) != null;
    }

    private static void warn(Project project) {
        String text =
                "Install sealconf, or set its path, to see mistakes and suggestions. "
                        + "\"%s\" was not found.".formatted(SealconfSettings.path());
        new Notification("Seal Config", "Cannot check Seal Config files", text, NotificationType.WARNING)
                .addAction(
                        NotificationAction.createSimpleExpiring(
                                "Open settings",
                                () ->
                                        ShowSettingsUtil.getInstance()
                                                .showSettingsDialog(
                                                        project, SealconfConfigurable.class)))
                .notify(project);
    }

    private static final class Descriptor extends ProjectWideLspClientDescriptor {
        Descriptor(Project project) {
            super(project, "Seal Config");
        }

        @Override
        public boolean isSupportedFile(VirtualFile file) {
            return isSupported(file);
        }

        @Override
        public String getLanguageId(VirtualFile file) {
            return "sealconf";
        }

        @Override
        public GeneralCommandLine createCommandLine() {
            // Windows looks for programs in the working directory first, so that must
            // not be the project.
            return new GeneralCommandLine(SealconfSettings.path(), "lsp")
                    .withWorkingDirectory(Path.of(System.getProperty("user.home")));
        }

        @Override
        public Object createInitializationOptions() {
            return Map.of("template", SealconfSettings.template(getProject()));
        }
    }
}
