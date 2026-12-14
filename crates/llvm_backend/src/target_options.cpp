#include "llvm-c/TargetMachine.h"
#include "llvm/ADT/SmallVector.h"
#include "llvm/IR/Module.h"
#include "llvm/MC/MCAsmBackend.h"
#include "llvm/MC/MCAsmInfo.h"
#include "llvm/MC/MCCodeEmitter.h"
#include "llvm/MC/MCContext.h"
#include "llvm/MC/MCInstrInfo.h"
#include "llvm/MC/MCObjectFileInfo.h"
#include "llvm/MC/MCObjectWriter.h"
#include "llvm/MC/MCParser/MCAsmParser.h"
#include "llvm/MC/MCParser/MCTargetAsmParser.h"
#include "llvm/MC/MCRegisterInfo.h"
#include "llvm/MC/MCStreamer.h"
#include "llvm/MC/MCSubtargetInfo.h"
#include "llvm/MC/TargetRegistry.h"
#include "llvm/Support/MemoryBuffer.h"
#include "llvm/Support/SourceMgr.h"
#include "llvm/Support/raw_ostream.h"
#include "llvm/Target/TargetMachine.h"

using ByteSink = void (*)(void *, const char *, size_t);

extern "C" void tuzo_llvm_enable_init_array(LLVMTargetMachineRef machine) {
  reinterpret_cast<llvm::TargetMachine *>(machine)->Options.UseInitArray = true;
}

extern "C" int tuzo_llvm_compatible_layout(LLVMTargetMachineRef machine,
                                          LLVMModuleRef module) {
  // LLVM MachineFunction.cpp:MachineFunction requires target-compatible layout.
  return reinterpret_cast<llvm::TargetMachine *>(machine)
      ->isCompatibleDataLayout(llvm::unwrap(module)->getDataLayout());
}

extern "C" int tuzo_llvm_assemble(const char *path, const char *source,
                                  size_t sourceSize, const char *target,
                                  int pic, void *output, ByteSink writeObject,
                                  void *diagnostics, ByteSink writeDiagnostic) {
  using namespace llvm;
  auto report = [&](StringRef text) {
    writeDiagnostic(diagnostics, text.data(), text.size());
  };
  auto input = source
      ? ErrorOr<std::unique_ptr<MemoryBuffer>>(
            MemoryBuffer::getMemBufferCopy(StringRef(source, sourceSize), path))
      : MemoryBuffer::getFile(path);
  if (!input) {
    report(std::string(path) + ": error: " + input.getError().message());
    return 1;
  }
  Triple triple(target);
  std::string error;
  const auto *platform = TargetRegistry::lookupTarget(triple, error);
  if (!platform) {
    report(error);
    return 1;
  }

  auto print = [](const SMDiagnostic &diag, void *opaque) {
    auto &sink = *static_cast<decltype(report) *>(opaque);
    std::string text;
    raw_string_ostream stream(text);
    diag.print(nullptr, stream, false);
    sink(text);
  };
  SourceMgr sources;
  sources.setDiagHandler(print, &report);
  sources.AddNewSourceBuffer(std::move(*input), SMLoc());

  // clang/tools/driver/cc1as_main.cpp:ExecuteAssembler sets up the Mach-O streamer before parsing.
  MCTargetOptions options;
  auto registers = std::unique_ptr<MCRegisterInfo>(platform->createMCRegInfo(triple));
  auto info = std::unique_ptr<MCAsmInfo>(platform->createMCAsmInfo(*registers, triple, options));
  auto subtarget = std::unique_ptr<MCSubtargetInfo>(platform->createMCSubtargetInfo(triple, "generic", ""));
  MCContext context(triple, *info, *registers, *subtarget, &sources);
  context.setDiagnosticHandler([&](const SMDiagnostic &diag, bool, const SourceMgr &,
                                   std::vector<const MDNode *> &) { print(diag, &report); });
  auto objectInfo = std::unique_ptr<MCObjectFileInfo>(platform->createMCObjectFileInfo(context, pic != 0));
  context.setObjectFileInfo(objectInfo.get());

  SmallVector<char, 0> bytes;
  raw_svector_ostream stream(bytes);
  auto instructions = std::unique_ptr<MCInstrInfo>(platform->createMCInstrInfo());
  auto backend = std::unique_ptr<MCAsmBackend>(platform->createMCAsmBackend(*subtarget, *registers, options));
  auto emitter = std::unique_ptr<MCCodeEmitter>(platform->createMCCodeEmitter(*instructions, context));
  auto writer = backend->createObjectWriter(stream);
  auto object = std::unique_ptr<MCStreamer>(platform->createMCObjectStreamer(
      triple, context, std::move(backend), std::move(writer), std::move(emitter), *subtarget));
  object->emitVersionForTarget(triple, {}, nullptr, {});
  auto parser = std::unique_ptr<MCAsmParser>(createMCAsmParser(sources, context, *object, *info));
  auto targetParser = std::unique_ptr<MCTargetAsmParser>(platform->createMCAsmParser(*subtarget, *parser, *instructions));
  parser->setTargetParser(*targetParser);
  if (parser->Run(false) || context.hadError())
    return 1;
  writeObject(output, bytes.data(), bytes.size());
  return 0;
}
