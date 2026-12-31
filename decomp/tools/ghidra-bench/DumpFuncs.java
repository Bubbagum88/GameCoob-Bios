// Dumps functions + class namespaces for benchmarking. Arg0 = output path.
import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.*;
import ghidra.program.model.symbol.*;
import java.io.*;
public class DumpFuncs extends GhidraScript {
  @Override public void run() throws Exception {
    String out = getScriptArgs()[0];
    try (PrintWriter w = new PrintWriter(new FileWriter(out))) {
      FunctionIterator it = currentProgram.getFunctionManager().getFunctions(true);
      while (it.hasNext()) {
        Function f = it.next();
        Symbol s = f.getSymbol();
        w.printf("F\t%08X\t%d\t%s\t%s\t%s\t%s\t%d\t%s%n", f.getEntryPoint().getOffset(), f.getBody().getNumAddresses(),
          s.getName(true), s.getSource(), f.getSignatureSource(), f.getReturnType().getName(), f.getParameterCount(),
          f.getPrototypeString(false, false).replace('\t',' '));
      }
      SymbolIterator si = currentProgram.getSymbolTable().getAllSymbols(false);
      while (si.hasNext()) { Symbol s = si.next();
        if (s.getSymbolType() == SymbolType.CLASS) w.printf("C\t%s%n", s.getName(true));
        String n = s.getName(); if (n.startsWith("__vt") || n.contains("vtable")) w.printf("V\t%s%n", s.getName(true));
      }
    }
  }
}
