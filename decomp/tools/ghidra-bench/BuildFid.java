// Per-program: create (once) or open the FID db arg0 and add this program as a library, family arg1.
import ghidra.app.script.GhidraScript;
import ghidra.feature.fid.db.*;
import ghidra.feature.fid.service.*;
import java.io.File;
import java.util.*;
public class BuildFid extends GhidraScript {
  @Override public void run() throws Exception {
    String[] a = getScriptArgs();
    File db = new File(a[0]);
    FidFileManager m = FidFileManager.getInstance();
    if (!db.exists()) m.createNewFidDatabase(db);
    FidFile ff = m.addUserFidFile(db);
    try (FidDB fid = ff.getFidDB(true)) {
      FidService svc = new FidService();
      String name = currentProgram.getName();
      FidPopulateResult r = svc.createNewLibraryFromPrograms(fid, name, a[1], "GC-1.2.5n",
        List.of(currentProgram.getDomainFile()), (p) -> true, currentProgram.getLanguageID(), null, null, monitor);
      println("LIB " + name + " added " + r.getTotalAdded() + " attempted " + r.getTotalAttempted() + " excluded " + r.getTotalExcluded());
      fid.saveDatabase("add " + name, monitor);
    } finally { m.removeUserFile(ff); }
  }
}
