package io.github.thelinuxseal.sealconf;

import com.intellij.codeInsight.daemon.impl.HighlightInfo;
import com.intellij.lang.annotation.HighlightSeverity;
import com.intellij.notification.Notification;
import com.intellij.notification.Notifications;
import com.intellij.openapi.actionSystem.IdeActions;
import com.intellij.openapi.fileEditor.FileEditorManager;
import com.intellij.platform.lsp.api.LspClientManager;
import com.intellij.testFramework.PlatformTestUtil;
import com.intellij.testFramework.fixtures.BasePlatformTestCase;
import com.intellij.testFramework.fixtures.TempDirTestFixture;
import com.intellij.testFramework.fixtures.impl.TempDirTestFixtureImpl;
import java.util.ArrayList;
import java.util.List;
import java.util.function.BooleanSupplier;
import java.util.function.Supplier;

/** Runs the real language server in an IDE without a window. */
public class SealconfTest extends BasePlatformTestCase {
    @Override
    protected TempDirTestFixture createTempDirTestFixture() {
        // The server reads files from the disk, so they cannot be only in memory.
        return new TempDirTestFixtureImpl();
    }

    @Override
    protected void setUp() throws Exception {
        super.setUp();
        SealconfSettings.setPath(System.getProperty("sealconf.test.path"));
    }

    @Override
    protected void tearDown() throws Exception {
        try {
            LspClientManager.getInstance(getProject()).stopClients(SealconfLsp.class);
            SealconfSettings.setPath("");
        } finally {
            super.tearDown();
        }
    }

    private List<String> mistakes() {
        return myFixture.doHighlighting(HighlightSeverity.ERROR).stream()
                .map(HighlightInfo::getDescription)
                .toList();
    }

    private String openFile() {
        var editor = FileEditorManager.getInstance(getProject()).getSelectedEditor();
        return editor == null ? "nothing" : editor.getFile().getName();
    }

    private void waitForMistakes(int count) {
        waitFor(() -> mistakes().size() == count, () -> mistakes().toString());
    }

    private static void waitFor(BooleanSupplier condition, Supplier<String> state) {
        long end = System.currentTimeMillis() + 20_000;
        while (!condition.getAsBoolean()) {
            assertTrue("found " + state.get(), System.currentTimeMillis() < end);
            PlatformTestUtil.dispatchAllEventsInIdeEventQueue();
            try {
                Thread.sleep(50);
            } catch (InterruptedException e) {
                throw new AssertionError(e);
            }
        }
    }

    public void testEverything() {
        myFixture.addFileToProject("game.slcft", "// How bright.\nu8 level = 0 in 0..3;\nu8 lives;");
        myFixture.configureFromExistingVirtualFile(
                myFixture.addFileToProject("game.slcf", "level = 7;\nlives = 300;").getVirtualFile());
        assertEquals("textmate", myFixture.getFile().getLanguage().getID());

        waitForMistakes(2);
        assertTrue(mistakes().toString(), mistakes().get(0).contains("outside the range 0..3"));

        myFixture.getEditor().getCaretModel().moveToOffset(2);
        myFixture.performEditorAction(IdeActions.ACTION_GOTO_DECLARATION);
        waitFor(() -> openFile().equals("game.slcft"), this::openFile);

        myFixture.addFileToProject("other/game.slcft", "u8 level = 0; u8 lives = 3;");
        myFixture.configureFromExistingVirtualFile(
                myFixture.addFileToProject("other/game.slcf", "").getVirtualFile());
        myFixture.type("l");
        // An unfinished line is a mistake, so the server knows the file after this.
        waitForMistakes(1);
        myFixture.completeBasic();
        assertContainsElements(myFixture.getLookupElementStrings(), "level", "lives", "local");

        myFixture.addFileToProject("main.slcft", "obj video { u8 level; }");
        myFixture.addFileToProject("main.slcf", "video = import(\"./parts/part.slcf\");");
        myFixture.configureFromExistingVirtualFile(
                myFixture.addFileToProject("parts/part.slcf", "level = 300;").getVirtualFile());
        waitForMistakes(1);
        assertTrue(mistakes().toString(), mistakes().get(0).contains("`video.level`: 300"));
    }

    public void testSettings() {
        var page = new SealconfConfigurable(getProject());
        assertNotNull(page.createComponent());
        page.reset();
        assertFalse(page.isModified());
        SealconfSettings.setPath(" /other/sealconf ");
        assertTrue(page.isModified());
        page.reset();
        page.apply();
        assertEquals("/other/sealconf", SealconfSettings.path());
        SealconfSettings.setPath(" ");
        assertEquals("sealconf", SealconfSettings.path());
    }

    public void testMissingProgram() {
        List<String> shown = new ArrayList<>();
        getProject()
                .getMessageBus()
                .connect(getTestRootDisposable())
                .subscribe(
                        Notifications.TOPIC,
                        new Notifications() {
                            @Override
                            public void notify(Notification notification) {
                                shown.add(notification.getContent());
                            }
                        });
        SealconfSettings.setPath("/no/such/sealconf");
        for (String name : List.of("a.slcf", "b.slcf")) {
            var file = myFixture.addFileToProject(name, "").getVirtualFile();
            new SealconfLsp()
                    .fileOpened(getProject(), file, client -> fail("started a missing program"));
        }
        assertEquals(shown.toString(), 1, shown.size());
        assertTrue(shown.get(0), shown.get(0).contains("/no/such/sealconf"));
    }
}
