package io.github.thelinuxseal.sealconf;

import com.intellij.openapi.options.Configurable;
import com.intellij.openapi.project.Project;
import com.intellij.platform.lsp.api.LspClientManager;
import com.intellij.ui.components.JBLabel;
import com.intellij.ui.components.JBTextField;
import com.intellij.util.ui.FormBuilder;
import javax.swing.JComponent;
import javax.swing.JPanel;

/** The page in Settings | Tools | Seal Config. */
public final class SealconfConfigurable implements Configurable {
    private final Project project;
    private final JBTextField path = new JBTextField();
    private final JBTextField template = new JBTextField();

    public SealconfConfigurable(Project project) {
        this.project = project;
    }

    @Override
    public String getDisplayName() {
        return "Seal Config";
    }

    @Override
    public JComponent createComponent() {
        return FormBuilder.createFormBuilder()
                .addLabeledComponent(new JBLabel("Path to sealconf:"), path)
                .addTooltip("Its name is enough if it is in PATH.")
                .addLabeledComponent(new JBLabel("Default template:"), template)
                .addTooltip(
                        "For configs without a template of the same name in the same folder. "
                                + "Relative paths start at the project folder.")
                .addComponentFillVertically(new JPanel(), 0)
                .getPanel();
    }

    @Override
    public boolean isModified() {
        return !path.getText().strip().equals(SealconfSettings.path())
                || !template.getText().strip().equals(SealconfSettings.template(project));
    }

    @Override
    public void apply() {
        SealconfSettings.setPath(path.getText());
        SealconfSettings.setTemplate(project, template.getText());
        LspClientManager.getInstance(project).stopAndRestartClientsIfNeeded(SealconfLsp.class);
    }

    @Override
    public void reset() {
        path.setText(SealconfSettings.path());
        template.setText(SealconfSettings.template(project));
    }
}
