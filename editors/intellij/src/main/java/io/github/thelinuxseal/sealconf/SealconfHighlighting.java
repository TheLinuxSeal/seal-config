package io.github.thelinuxseal.sealconf;

import com.intellij.openapi.application.PathManager;
import java.nio.file.Path;
import java.util.List;
import org.jetbrains.plugins.textmate.api.TextMateBundleProvider;

/** Highlights with the files of the VS Code extension, which the build copies here. */
public final class SealconfHighlighting implements TextMateBundleProvider {
    @Override
    public List<PluginBundle> getBundles() {
        // The plugin's folder contains lib/<this jar> and textmate/.
        Path jar = PathManager.getJarForClass(SealconfHighlighting.class);
        if (jar == null) {
            return List.of();
        }
        Path bundle = jar.getParent().resolveSibling("textmate");
        return List.of(new PluginBundle("Seal Config", bundle));
    }
}
