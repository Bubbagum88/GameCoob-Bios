// Pre-script: attach the FID db at arg0 and make it active for analysis.
import ghidra.app.script.GhidraScript;
import ghidra.feature.fid.db.*;
import java.io.File;
public class AttachFid extends GhidraScript {
  @Override public void run() throws Exception {
    FidFileManager m = FidFileManager.getInstance();
    FidFile f = m.addUserFidFile(new File(getScriptArgs()[0]));
    f.setActive(true);
    println("FIDATTACH " + f + " active=" + f.isActive());
  }
}
