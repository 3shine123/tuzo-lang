target triple = "arm64-apple-macosx27.2.0"

%t20 = type { ptr, ptr, i64, ptr, ptr, ptr, i32, ptr, ptr, ptr }
%t22 = type { ptr, i32 }
%t24 = type { i64, i64, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr }
%t26 = type { ptr, i32, i32 }
%t28 = type { ptr, i32 }
%t30 = type { ptr, i32, i32, i32, i32 }
%t32 = type { ptr, i32, i32, i32, i32, i1, ptr, ptr }
%t35 = type { ptr, i32 }
%t38 = type { i64, i64, i64, i64, [20 x i8], i64, i64 }
%t41 = type { ptr, i32 }
%t50 = type { ptr, i32, i32, i16, i16, %t41, i32, ptr, ptr, ptr, ptr, ptr, %t41, ptr, i32, [3 x i8], [1 x i8], %t41, i32, i64 }
%t54 = type { i64, i32 }
%t59 = type { [32 x i32] }
%t74 = type { i64, i64 }
%t75 = type { ptr, i32, i32, ptr, ptr, i32 }
%t95 = type { ptr, i32 }
declare void @tuzo_release(ptr)

@orig_termios = internal global %t38 zeroinitializer
@.g1 = private unnamed_addr constant [7 x i8] c"\1B\5B\3F\32\35\68\00"
@__stdoutp = external global ptr
@.g3 = private unnamed_addr constant [7 x i8] c"\1B\5B\3F\32\35\6C\00"
@.g4 = private unnamed_addr constant [8 x i8] c"\1B\5B\32\4A\1B\5B\48\00"
@"TUZO_CLASS_$_FlappyEngine" = global %t20 { ptr @.g62, ptr @"TUZO_CLASS_$_NPObject", i64 48, ptr @"TUZO_VTABLE_$_FlappyEngine", ptr null, ptr null, i32 0, ptr @"CL_FlappyEngine$IM_dealloc$A_0", ptr null, ptr null }
@.g6 = private unnamed_addr constant [6 x i8] c"\61\6C\6C\6F\63\00"
@__tuzo_sel_alloc = internal global %t22 { ptr @.g6, i32 -1162757354 }
@.g8 = private unnamed_addr constant [22 x i8] c"\69\6E\69\74\57\69\74\68\57\69\64\74\68\3A\68\65\69\67\68\74\3A\00"
@__tuzo_sel_initWithWidth_height_ = internal global %t22 { ptr @.g8, i32 -471280440 }
@__tuzo_block_descriptor_0 = internal global %t74 { i64 0, i64 36 }
@_NSConcreteStackBlock = external global ptr
@.g12 = private unnamed_addr constant [22 x i8] c"\72\65\6E\64\65\72\57\69\74\68\53\63\6F\72\65\42\6C\6F\63\6B\3A\00"
@__tuzo_sel_renderWithScoreBlock_ = internal global %t22 { ptr @.g12, i32 -1339845924 }
@.g14 = private unnamed_addr constant [14 x i8] c"\70\72\6F\63\65\73\73\49\6E\66\75\74\3A\00"
@__tuzo_sel_processInfut_ = internal global %t22 { ptr @.g14, i32 -2000962562 }
@.g16 = private unnamed_addr constant [7 x i8] c"\75\70\64\61\74\65\00"
@__tuzo_sel_update = internal global %t22 { ptr @.g16, i32 672109684 }
@.g18 = private unnamed_addr constant [9 x i8] c"\67\61\6D\65\4F\76\65\72\00"
@__tuzo_sel_gameOver = internal global %t22 { ptr @.g18, i32 -1870162115 }
@.g20 = private unnamed_addr constant [54 x i8] c"\0A\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\0A\00"
@.g21 = private unnamed_addr constant [53 x i8] c"\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\47\41\4D\45\20\4F\56\45\52\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\0A\00"
@.g22 = private unnamed_addr constant [53 x i8] c"\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\0A\00"
@.g23 = private unnamed_addr constant [91 x i8] c"\20\F0\9F\92\80\20\E6\8F\90\E7\A4\BA\EF\BC\9A\E5\B0\8F\E9\B8\9F\E5\AE\8C\E7\BE\8E\E5\9D\A0\E6\AF\81\EF\BC\8C\E4\BD\86\E7\BC\96\E8\AF\91\E5\99\A8\E7\B1\BB\E5\9E\8B\E5\92\8C\20\41\52\43\20\E9\93\BE\E8\B7\AF\E8\BF\90\E8\A1\8C\E6\9E\81\E5\BA\A6\E5\AE\8C\E7\BE\8E\EF\BC\81\0A\00"
@.g24 = private unnamed_addr constant [8 x i8] c"\72\65\6C\65\61\73\65\00"
@__tuzo_sel_release = internal global %t22 { ptr @.g24, i32 272019070 }
@.g26 = private unnamed_addr constant [5 x i8] c"\69\6E\69\74\00"
@__tuzo_sel_init = internal global %t22 { ptr @.g26, i32 380752755 }
@"TUZO_CLASS_$_Bird" = global %t20 { ptr @.g57, ptr @"TUZO_CLASS_$_NPObject", i64 16, ptr @"TUZO_VTABLE_$_Bird", ptr null, ptr null, i32 0, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null }
@"TUZO_CLASS_$_Pipe" = global %t20 { ptr @.g60, ptr @"TUZO_CLASS_$_NPObject", i64 24, ptr @"TUZO_VTABLE_$_Pipe", ptr null, ptr null, i32 0, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null }
@.g30 = private unnamed_addr constant [23 x i8] c"\72\65\73\65\74\57\69\74\68\57\69\64\74\68\3A\68\65\69\67\68\74\3A\00"
@__tuzo_sel_resetWithWidth_height_ = internal global %t22 { ptr @.g30, i32 2030000841 }
@.g32 = private unnamed_addr constant [5 x i8] c"\66\6C\61\70\00"
@__tuzo_sel_flap = internal global %t22 { ptr @.g32, i32 -890585778 }
@.g34 = private unnamed_addr constant [5 x i8] c"\66\61\6C\6C\00"
@__tuzo_sel_fall = internal global %t22 { ptr @.g34, i32 -128317600 }
@.g36 = private unnamed_addr constant [9 x i8] c"\6D\6F\76\65\4C\65\66\74\00"
@__tuzo_sel_moveLeft = internal global %t22 { ptr @.g36, i32 -2095842379 }
@.g38 = private unnamed_addr constant [2 x i8] c"\79\00"
@__tuzo_sel_y = internal global %t22 { ptr @.g38, i32 -66302220 }
@.g40 = private unnamed_addr constant [2 x i8] c"\78\00"
@__tuzo_sel_x = internal global %t22 { ptr @.g40, i32 -49524601 }
@.g42 = private unnamed_addr constant [5 x i8] c"\67\61\70\59\00"
@__tuzo_sel_gapY = internal global %t22 { ptr @.g42, i32 308928290 }
@.g44 = private unnamed_addr constant [10 x i8] c"\67\61\70\48\65\69\67\68\74\00"
@__tuzo_sel_gapHeight = internal global %t22 { ptr @.g44, i32 -1379837904 }
@.g46 = private unnamed_addr constant [4 x i8] c"\1B\5B\48\00"
@.g47 = private unnamed_addr constant [65 x i8] c"\20\20\20\20\20\20\20\20\20\F0\9F\95\8A\EF\B8\8F\20\20\4D\49\43\52\49\54\20\E7\BB\88\E7\AB\AF\E7\AC\A8\E9\B8\9F\E5\85\88\E9\A3\9E\20\28\46\6C\61\70\70\79\20\42\69\72\64\29\20\20\20\20\20\20\0A\00"
@.g48 = private unnamed_addr constant [2 x i8] c"\23\00"
@.g49 = private unnamed_addr constant [2 x i8] c"\3E\00"
@.g50 = private unnamed_addr constant [2 x i8] c"\58\00"
@.g51 = private unnamed_addr constant [2 x i8] c"\20\00"
@.g52 = private unnamed_addr constant [2 x i8] c"\0A\00"
@.g53 = private unnamed_addr constant [56 x i8] c"\20\5B\43\55\52\52\45\4E\54\20\53\43\4F\52\45\5D\3A\20\25\64\20\70\74\73\20\7C\20\28\53\50\41\43\45\20\74\6F\20\46\6C\61\70\2C\20\51\20\74\6F\20\51\75\69\74\29\20\0A\00"
@.g54 = private unnamed_addr constant [8 x i8] c"\64\65\61\6C\6C\6F\63\00"
@__tuzo_sel_dealloc = internal global %t22 { ptr @.g54, i32 -644702541 }
@"TUZO_VTABLE_$_Bird" = global %t24 { i64 0, i64 0, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_description$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_Bird$IM_init$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_isEqual$A_1", ptr null, ptr null, ptr @"CL_tuzo_root$IM_isKindOfClass$A_1", ptr @"CL_tuzo_root$IM_isKindOf$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_release$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_retain$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_Bird$IM_fall$A_0", ptr @"CL_Bird$IM_flap$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_Bird$IM_y$A_0" }
@.g57 = private unnamed_addr constant [5 x i8] c"\42\69\72\64\00"
@"TUZO_CLASS_$_NPObject" = external global %t20
@"TUZO_VTABLE_$_Pipe" = global %t24 { i64 0, i64 0, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_description$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_Pipe$IM_init$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_isEqual$A_1", ptr null, ptr null, ptr @"CL_tuzo_root$IM_isKindOfClass$A_1", ptr @"CL_tuzo_root$IM_isKindOf$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_release$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_retain$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_Pipe$IM_gapHeight$A_0", ptr @"CL_Pipe$IM_gapY$A_0", ptr null, ptr @"CL_Pipe$IM_moveLeft$A_0", ptr null, ptr null, ptr @"CL_Pipe$IM_resetWithWidth$A_2$A_height", ptr null, ptr @"CL_Pipe$IM_x$A_0", ptr null }
@.g60 = private unnamed_addr constant [5 x i8] c"\50\69\70\65\00"
@"TUZO_VTABLE_$_FlappyEngine" = global %t24 { i64 0, i64 0, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_FlappyEngine$IM_dealloc$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_description$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_init$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_isEqual$A_1", ptr null, ptr null, ptr @"CL_tuzo_root$IM_isKindOfClass$A_1", ptr @"CL_tuzo_root$IM_isKindOf$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_release$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_retain$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_FlappyEngine$IM_gameOver$A_0", ptr null, ptr null, ptr @"CL_FlappyEngine$IM_initWithWidth$A_2$A_height", ptr null, ptr @"CL_FlappyEngine$IM_processInfut$A_1", ptr @"CL_FlappyEngine$IM_renderWithScoreBlock$A_1", ptr null, ptr @"CL_FlappyEngine$IM_update$A_0", ptr null, ptr null }
@.g62 = private unnamed_addr constant [13 x i8] c"\46\6C\61\70\70\79\45\6E\67\69\6E\65\00"

define weak ptr @"CL_Bird$IM_init$A_0"(ptr %v247, [2 x i64] %a248) {
bb0:
  %v249 = alloca ptr
  %sp248 = alloca [2 x i64], align 8
  store [2 x i64] %a248, ptr %sp248, align 8
  %v248 = load %t22, ptr %sp248, align 8
  %ca0.6.a1 = alloca [2 x i64], align 8
  store ptr %v247, ptr %v249, align 8
  %v250 = load ptr, ptr %v249, align 8
  %v251 = bitcast ptr %v250 to ptr
  %v252 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v253 = load %t22, ptr %v252, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.6.a1, align 8
  store %t22 %v253, ptr %ca0.6.a1, align 8
  %ca0.6.a1.v = load [2 x i64], ptr %ca0.6.a1, align 8
  %v254 = call ptr @"CL_NPObject$IM_init$A_0"(ptr %v251, [2 x i64] %ca0.6.a1.v)
  %v255 = bitcast ptr %v254 to ptr
  store ptr %v255, ptr %v249, align 8
  %v256 = load ptr, ptr %v249, align 8
  %v257 = inttoptr i64 0 to ptr
  %v258 = icmp eq ptr %v256, %v257
  %v259 = icmp eq i1 %v258, false
  br i1 %v259, label %bb1, label %bb2
bb1:
  %v260 = load ptr, ptr %v249, align 8
  %v261 = getelementptr inbounds %t26, ptr %v260, i32 0, i32 2
  %v262 = add i32 6, 0
  store i32 %v262, ptr %v261, align 1
  br label %bb3
bb2:
  br label %bb3
bb3:
  %v263 = load ptr, ptr %v249, align 8
  %v264 = bitcast ptr %v263 to ptr
  ret ptr %v264
}

define weak i32 @"CL_Bird$IM_y$A_0"(ptr %v265, [2 x i64] %a266) {
bb0:
  %v267 = alloca ptr
  %sp266 = alloca [2 x i64], align 8
  store [2 x i64] %a266, ptr %sp266, align 8
  %v266 = load %t22, ptr %sp266, align 8
  store ptr %v265, ptr %v267, align 8
  %v268 = load ptr, ptr %v267, align 8
  %v269 = getelementptr inbounds %t26, ptr %v268, i32 0, i32 2
  %v270 = load i32, ptr %v269, align 1
  ret i32 %v270
}

define weak void @"CL_Bird$IM_flap$A_0"(ptr %v271, [2 x i64] %a272) {
bb0:
  %v273 = alloca ptr
  %sp272 = alloca [2 x i64], align 8
  store [2 x i64] %a272, ptr %sp272, align 8
  %v272 = load %t22, ptr %sp272, align 8
  store ptr %v271, ptr %v273, align 8
  %v274 = load ptr, ptr %v273, align 8
  %v275 = getelementptr inbounds %t26, ptr %v274, i32 0, i32 2
  %v276 = load i32, ptr %v275, align 1
  %v277 = add i32 2, 0
  %v278 = sub nsw i32 %v276, %v277
  store i32 %v278, ptr %v275, align 1
  %v279 = load ptr, ptr %v273, align 8
  %v280 = getelementptr inbounds %t26, ptr %v279, i32 0, i32 2
  %v281 = load i32, ptr %v280, align 1
  %v282 = add i32 1, 0
  %v283 = icmp slt i32 %v281, %v282
  br i1 %v283, label %bb1, label %bb2
bb1:
  %v284 = load ptr, ptr %v273, align 8
  %v285 = getelementptr inbounds %t26, ptr %v284, i32 0, i32 2
  %v286 = add i32 1, 0
  store i32 %v286, ptr %v285, align 1
  br label %bb3
bb2:
  br label %bb3
bb3:
  ret void
}

define weak void @"CL_Bird$IM_fall$A_0"(ptr %v287, [2 x i64] %a288) {
bb0:
  %v289 = alloca ptr
  %sp288 = alloca [2 x i64], align 8
  store [2 x i64] %a288, ptr %sp288, align 8
  %v288 = load %t22, ptr %sp288, align 8
  store ptr %v287, ptr %v289, align 8
  %v290 = load ptr, ptr %v289, align 8
  %v291 = getelementptr inbounds %t26, ptr %v290, i32 0, i32 2
  %v292 = load i32, ptr %v291, align 1
  %v293 = add i32 1, 0
  %v294 = add nsw i32 %v292, %v293
  store i32 %v294, ptr %v291, align 1
  ret void
}

define weak ptr @"CL_Pipe$IM_init$A_0"(ptr %v295, [2 x i64] %a296) {
bb0:
  %v297 = alloca ptr
  %sp296 = alloca [2 x i64], align 8
  store [2 x i64] %a296, ptr %sp296, align 8
  %v296 = load %t22, ptr %sp296, align 8
  %ca0.6.a1 = alloca [2 x i64], align 8
  store ptr %v295, ptr %v297, align 8
  %v298 = load ptr, ptr %v297, align 8
  %v299 = bitcast ptr %v298 to ptr
  %v300 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v301 = load %t22, ptr %v300, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.6.a1, align 8
  store %t22 %v301, ptr %ca0.6.a1, align 8
  %ca0.6.a1.v = load [2 x i64], ptr %ca0.6.a1, align 8
  %v302 = call ptr @"CL_NPObject$IM_init$A_0"(ptr %v299, [2 x i64] %ca0.6.a1.v)
  %v303 = bitcast ptr %v302 to ptr
  store ptr %v303, ptr %v297, align 8
  %v304 = load ptr, ptr %v297, align 8
  %v305 = inttoptr i64 0 to ptr
  %v306 = icmp eq ptr %v304, %v305
  %v307 = icmp eq i1 %v306, false
  br i1 %v307, label %bb1, label %bb2
bb1:
  %v308 = load ptr, ptr %v297, align 8
  %v309 = getelementptr inbounds %t30, ptr %v308, i32 0, i32 2
  %v310 = add i32 0, 0
  store i32 %v310, ptr %v309, align 1
  %v311 = load ptr, ptr %v297, align 8
  %v312 = getelementptr inbounds %t30, ptr %v311, i32 0, i32 3
  %v313 = add i32 4, 0
  store i32 %v313, ptr %v312, align 1
  %v314 = load ptr, ptr %v297, align 8
  %v315 = getelementptr inbounds %t30, ptr %v314, i32 0, i32 4
  %v316 = add i32 4, 0
  store i32 %v316, ptr %v315, align 1
  br label %bb3
bb2:
  br label %bb3
bb3:
  %v317 = load ptr, ptr %v297, align 8
  %v318 = bitcast ptr %v317 to ptr
  ret ptr %v318
}

define weak i32 @"CL_Pipe$IM_x$A_0"(ptr %v319, [2 x i64] %a320) {
bb0:
  %v321 = alloca ptr
  %sp320 = alloca [2 x i64], align 8
  store [2 x i64] %a320, ptr %sp320, align 8
  %v320 = load %t22, ptr %sp320, align 8
  store ptr %v319, ptr %v321, align 8
  %v322 = load ptr, ptr %v321, align 8
  %v323 = getelementptr inbounds %t30, ptr %v322, i32 0, i32 2
  %v324 = load i32, ptr %v323, align 1
  ret i32 %v324
}

define weak i32 @"CL_Pipe$IM_gapY$A_0"(ptr %v325, [2 x i64] %a326) {
bb0:
  %v327 = alloca ptr
  %sp326 = alloca [2 x i64], align 8
  store [2 x i64] %a326, ptr %sp326, align 8
  %v326 = load %t22, ptr %sp326, align 8
  store ptr %v325, ptr %v327, align 8
  %v328 = load ptr, ptr %v327, align 8
  %v329 = getelementptr inbounds %t30, ptr %v328, i32 0, i32 3
  %v330 = load i32, ptr %v329, align 1
  ret i32 %v330
}

define weak i32 @"CL_Pipe$IM_gapHeight$A_0"(ptr %v331, [2 x i64] %a332) {
bb0:
  %v333 = alloca ptr
  %sp332 = alloca [2 x i64], align 8
  store [2 x i64] %a332, ptr %sp332, align 8
  %v332 = load %t22, ptr %sp332, align 8
  store ptr %v331, ptr %v333, align 8
  %v334 = load ptr, ptr %v333, align 8
  %v335 = getelementptr inbounds %t30, ptr %v334, i32 0, i32 4
  %v336 = load i32, ptr %v335, align 1
  ret i32 %v336
}

define weak void @"CL_Pipe$IM_moveLeft$A_0"(ptr %v337, [2 x i64] %a338) {
bb0:
  %v339 = alloca ptr
  %sp338 = alloca [2 x i64], align 8
  store [2 x i64] %a338, ptr %sp338, align 8
  %v338 = load %t22, ptr %sp338, align 8
  store ptr %v337, ptr %v339, align 8
  %v340 = load ptr, ptr %v339, align 8
  %v341 = getelementptr inbounds %t30, ptr %v340, i32 0, i32 2
  %v342 = load i32, ptr %v341, align 1
  %v343 = add i32 1, 0
  %v344 = sub nsw i32 %v342, %v343
  store i32 %v344, ptr %v341, align 1
  ret void
}

define weak void @"CL_Pipe$IM_resetWithWidth$A_2$A_height"(ptr %v345, [2 x i64] %a346, i32 %v347, i32 %v348) {
bb0:
  %v349 = alloca ptr
  %sp346 = alloca [2 x i64], align 8
  store [2 x i64] %a346, ptr %sp346, align 8
  %v346 = load %t22, ptr %sp346, align 8
  store ptr %v345, ptr %v349, align 8
  %v350 = load ptr, ptr %v349, align 8
  %v351 = getelementptr inbounds %t30, ptr %v350, i32 0, i32 2
  %v352 = add i32 2, 0
  %v353 = sub nsw i32 %v347, %v352
  store i32 %v353, ptr %v351, align 1
  %v354 = load ptr, ptr %v349, align 8
  %v355 = getelementptr inbounds %t30, ptr %v354, i32 0, i32 3
  %v356 = call i32 @rand()
  %v357 = load ptr, ptr %v349, align 8
  %v358 = getelementptr inbounds %t30, ptr %v357, i32 0, i32 4
  %v359 = load i32, ptr %v358, align 1
  %v360 = sub nsw i32 %v348, %v359
  %v361 = add i32 3, 0
  %v362 = sub nsw i32 %v360, %v361
  %v363 = srem i32 %v356, %v362
  %v364 = add i32 2, 0
  %v365 = add nsw i32 %v363, %v364
  store i32 %v365, ptr %v355, align 1
  ret void
}

define weak ptr @"CL_FlappyEngine$IM_initWithWidth$A_2$A_height"(ptr %v366, [2 x i64] %a367, i32 %v368, i32 %v369) {
bb0:
  %v370 = alloca ptr
  %v399 = alloca ptr
  %v423 = alloca ptr
  %sp367 = alloca [2 x i64], align 8
  store [2 x i64] %a367, ptr %sp367, align 8
  %v367 = load %t22, ptr %sp367, align 8
  %ca0.8.a1 = alloca [2 x i64], align 8
  %ca1.20.a1 = alloca [2 x i64], align 8
  %ca3.10.a1 = alloca [2 x i64], align 8
  %ca5.9.a1 = alloca [2 x i64], align 8
  %ca6.10.a1 = alloca [2 x i64], align 8
  %ca9.16.a1 = alloca [2 x i64], align 8
  store ptr %v366, ptr %v370, align 8
  %v371 = load ptr, ptr %v370, align 8
  %v372 = bitcast ptr %v371 to ptr
  %v373 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v374 = load %t22, ptr %v373, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.8.a1, align 8
  store %t22 %v374, ptr %ca0.8.a1, align 8
  %ca0.8.a1.v = load [2 x i64], ptr %ca0.8.a1, align 8
  %v375 = call ptr @"CL_NPObject$IM_init$A_0"(ptr %v372, [2 x i64] %ca0.8.a1.v)
  %v376 = bitcast ptr %v375 to ptr
  store ptr %v376, ptr %v370, align 8
  %v377 = load ptr, ptr %v370, align 8
  %v378 = inttoptr i64 0 to ptr
  %v379 = icmp eq ptr %v377, %v378
  %v380 = icmp eq i1 %v379, false
  br i1 %v380, label %bb1, label %bb2
bb1:
  %v381 = load ptr, ptr %v370, align 8
  %v382 = getelementptr inbounds %t32, ptr %v381, i32 0, i32 2
  store i32 %v368, ptr %v382, align 1
  %v383 = load ptr, ptr %v370, align 8
  %v384 = getelementptr inbounds %t32, ptr %v383, i32 0, i32 3
  store i32 %v369, ptr %v384, align 1
  %v385 = load ptr, ptr %v370, align 8
  %v386 = getelementptr inbounds %t32, ptr %v385, i32 0, i32 4
  %v387 = add i32 0, 0
  store i32 %v387, ptr %v386, align 1
  %v388 = load ptr, ptr %v370, align 8
  %v389 = getelementptr inbounds %t32, ptr %v388, i32 0, i32 5
  %v390 = add i32 0, 0
  %v391 = icmp ne i32 %v390, 0
  store i1 %v391, ptr %v389, align 1
  %v392 = load ptr, ptr %v370, align 8
  %v393 = getelementptr inbounds %t32, ptr %v392, i32 0, i32 6
  %v394 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_Bird", i32 0
  %v395 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v396 = load %t22, ptr %v395, align 8
  store [2 x i64] zeroinitializer, ptr %ca1.20.a1, align 8
  store %t22 %v396, ptr %ca1.20.a1, align 8
  %ca1.20.a1.v = load [2 x i64], ptr %ca1.20.a1, align 8
  %v397 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v394, [2 x i64] %ca1.20.a1.v)
  %v398 = bitcast ptr %v397 to ptr
  %v400 = inttoptr i64 0 to ptr
  %v401 = inttoptr i64 0 to ptr
  %v402 = icmp eq ptr %v398, %v401
  br i1 %v402, label %bb4, label %bb3
bb2:
  br label %bb12
bb3:
  %v403 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v404 = load %t22, ptr %v403, align 8
  %v405 = getelementptr inbounds %t26, ptr %v398, i32 0, i32 0
  %v406 = load ptr, ptr %v405, align 1
  %v407 = getelementptr inbounds %t20, ptr %v406, i32 0, i32 3
  %v408 = load ptr, ptr %v407, align 1
  %v409 = bitcast ptr %v408 to ptr
  %v410 = getelementptr inbounds %t24, ptr %v409, i32 0, i32 125
  %v411 = load ptr, ptr %v410, align 1
  %v412 = bitcast ptr %v411 to ptr
  store [2 x i64] zeroinitializer, ptr %ca3.10.a1, align 8
  store %t22 %v404, ptr %ca3.10.a1, align 8
  %ca3.10.a1.v = load [2 x i64], ptr %ca3.10.a1, align 8
  %v413 = call ptr %v412(ptr %v398, [2 x i64] %ca3.10.a1.v)
  store ptr %v413, ptr %v399, align 8
  br label %bb5
bb4:
  store ptr %v400, ptr %v399, align 8
  br label %bb5
bb5:
  %v414 = load ptr, ptr %v399, align 8
  %v415 = bitcast ptr %v414 to ptr
  %arc.old.5.3 = load ptr, ptr %v393, align 1
  store ptr %v415, ptr %v393, align 1
  call void @tuzo_release(ptr %arc.old.5.3)
  %v416 = load ptr, ptr %v370, align 8
  %v417 = getelementptr inbounds %t32, ptr %v416, i32 0, i32 7
  %v418 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_Pipe", i32 0
  %v419 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v420 = load %t22, ptr %v419, align 8
  store [2 x i64] zeroinitializer, ptr %ca5.9.a1, align 8
  store %t22 %v420, ptr %ca5.9.a1, align 8
  %ca5.9.a1.v = load [2 x i64], ptr %ca5.9.a1, align 8
  %v421 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v418, [2 x i64] %ca5.9.a1.v)
  %v422 = bitcast ptr %v421 to ptr
  %v424 = inttoptr i64 0 to ptr
  %v425 = inttoptr i64 0 to ptr
  %v426 = icmp eq ptr %v422, %v425
  br i1 %v426, label %bb7, label %bb6
bb6:
  %v427 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v428 = load %t22, ptr %v427, align 8
  %v429 = getelementptr inbounds %t30, ptr %v422, i32 0, i32 0
  %v430 = load ptr, ptr %v429, align 1
  %v431 = getelementptr inbounds %t20, ptr %v430, i32 0, i32 3
  %v432 = load ptr, ptr %v431, align 1
  %v433 = bitcast ptr %v432 to ptr
  %v434 = getelementptr inbounds %t24, ptr %v433, i32 0, i32 125
  %v435 = load ptr, ptr %v434, align 1
  %v436 = bitcast ptr %v435 to ptr
  store [2 x i64] zeroinitializer, ptr %ca6.10.a1, align 8
  store %t22 %v428, ptr %ca6.10.a1, align 8
  %ca6.10.a1.v = load [2 x i64], ptr %ca6.10.a1, align 8
  %v437 = call ptr %v436(ptr %v422, [2 x i64] %ca6.10.a1.v)
  store ptr %v437, ptr %v423, align 8
  br label %bb8
bb7:
  store ptr %v424, ptr %v423, align 8
  br label %bb8
bb8:
  %v438 = load ptr, ptr %v423, align 8
  %v439 = bitcast ptr %v438 to ptr
  %arc.old.8.3 = load ptr, ptr %v417, align 1
  store ptr %v439, ptr %v417, align 1
  call void @tuzo_release(ptr %arc.old.8.3)
  %v440 = load ptr, ptr %v370, align 8
  %v441 = getelementptr inbounds %t32, ptr %v440, i32 0, i32 7
  %v442 = load ptr, ptr %v441, align 1
  %v443 = inttoptr i64 0 to ptr
  %v444 = icmp eq ptr %v442, %v443
  br i1 %v444, label %bb10, label %bb9
bb9:
  %v445 = getelementptr inbounds %t22, ptr @__tuzo_sel_resetWithWidth_height_, i32 0
  %v446 = load %t22, ptr %v445, align 8
  %v447 = load ptr, ptr %v370, align 8
  %v448 = getelementptr inbounds %t32, ptr %v447, i32 0, i32 2
  %v449 = load i32, ptr %v448, align 1
  %v450 = load ptr, ptr %v370, align 8
  %v451 = getelementptr inbounds %t32, ptr %v450, i32 0, i32 3
  %v452 = load i32, ptr %v451, align 1
  %v453 = getelementptr inbounds %t30, ptr %v442, i32 0, i32 0
  %v454 = load ptr, ptr %v453, align 1
  %v455 = getelementptr inbounds %t20, ptr %v454, i32 0, i32 3
  %v456 = load ptr, ptr %v455, align 1
  %v457 = bitcast ptr %v456 to ptr
  %v458 = getelementptr inbounds %t24, ptr %v457, i32 0, i32 341
  %v459 = load ptr, ptr %v458, align 1
  %v460 = bitcast ptr %v459 to ptr
  store [2 x i64] zeroinitializer, ptr %ca9.16.a1, align 8
  store %t22 %v446, ptr %ca9.16.a1, align 8
  %ca9.16.a1.v = load [2 x i64], ptr %ca9.16.a1, align 8
  call void %v460(ptr %v442, [2 x i64] %ca9.16.a1.v, i32 %v449, i32 %v452)
  br label %bb11
bb10:
  br label %bb11
bb11:
  br label %bb12
bb12:
  %v461 = load ptr, ptr %v370, align 8
  %v462 = bitcast ptr %v461 to ptr
  ret ptr %v462
}

define weak i1 @"CL_FlappyEngine$IM_gameOver$A_0"(ptr %v463, [2 x i64] %a464) {
bb0:
  %v465 = alloca ptr
  %sp464 = alloca [2 x i64], align 8
  store [2 x i64] %a464, ptr %sp464, align 8
  %v464 = load %t22, ptr %sp464, align 8
  store ptr %v463, ptr %v465, align 8
  %v466 = load ptr, ptr %v465, align 8
  %v467 = getelementptr inbounds %t32, ptr %v466, i32 0, i32 5
  %v468 = load i1, ptr %v467, align 1
  ret i1 %v468
}

define weak void @"CL_FlappyEngine$IM_processInfut$A_1"(ptr %v469, [2 x i64] %a470, i8 %v471) {
bb0:
  %v472 = alloca ptr
  %v477 = alloca i1
  %v483 = alloca i1
  %v508 = alloca i1
  %sp470 = alloca [2 x i64], align 8
  store [2 x i64] %a470, ptr %sp470, align 8
  %v470 = load %t22, ptr %sp470, align 8
  %ca7.10.a1 = alloca [2 x i64], align 8
  store ptr %v469, ptr %v472, align 8
  %v473 = add i8 32, 0
  %v474 = sext i8 %v471 to i32
  %v475 = sext i8 %v473 to i32
  %v476 = icmp eq i32 %v474, %v475
  store i1 %v476, ptr %v477, align 1
  br i1 %v476, label %bb2, label %bb1
bb1:
  %v478 = add i8 119, 0
  %v479 = sext i8 %v471 to i32
  %v480 = sext i8 %v478 to i32
  %v481 = icmp eq i32 %v479, %v480
  store i1 %v481, ptr %v477, align 1
  br label %bb2
bb2:
  %v482 = load i1, ptr %v477, align 1
  store i1 %v482, ptr %v483, align 1
  br i1 %v482, label %bb4, label %bb3
bb3:
  %v484 = add i8 87, 0
  %v485 = sext i8 %v471 to i32
  %v486 = sext i8 %v484 to i32
  %v487 = icmp eq i32 %v485, %v486
  store i1 %v487, ptr %v483, align 1
  br label %bb4
bb4:
  %v488 = load i1, ptr %v483, align 1
  br i1 %v488, label %bb5, label %bb6
bb5:
  %v489 = load ptr, ptr %v472, align 8
  %v490 = getelementptr inbounds %t32, ptr %v489, i32 0, i32 6
  %v491 = load ptr, ptr %v490, align 1
  %v492 = inttoptr i64 0 to ptr
  %v493 = icmp eq ptr %v491, %v492
  br i1 %v493, label %bb8, label %bb7
bb6:
  %v504 = add i8 113, 0
  %v505 = sext i8 %v471 to i32
  %v506 = sext i8 %v504 to i32
  %v507 = icmp eq i32 %v505, %v506
  store i1 %v507, ptr %v508, align 1
  br i1 %v507, label %bb11, label %bb10
bb7:
  %v494 = getelementptr inbounds %t22, ptr @__tuzo_sel_flap, i32 0
  %v495 = load %t22, ptr %v494, align 8
  %v496 = getelementptr inbounds %t26, ptr %v491, i32 0, i32 0
  %v497 = load ptr, ptr %v496, align 1
  %v498 = getelementptr inbounds %t20, ptr %v497, i32 0, i32 3
  %v499 = load ptr, ptr %v498, align 1
  %v500 = bitcast ptr %v499 to ptr
  %v501 = getelementptr inbounds %t24, ptr %v500, i32 0, i32 333
  %v502 = load ptr, ptr %v501, align 1
  %v503 = bitcast ptr %v502 to ptr
  store [2 x i64] zeroinitializer, ptr %ca7.10.a1, align 8
  store %t22 %v495, ptr %ca7.10.a1, align 8
  %ca7.10.a1.v = load [2 x i64], ptr %ca7.10.a1, align 8
  call void %v503(ptr %v491, [2 x i64] %ca7.10.a1.v)
  br label %bb9
bb8:
  br label %bb9
bb9:
  br label %bb15
bb10:
  %v509 = add i8 81, 0
  %v510 = sext i8 %v471 to i32
  %v511 = sext i8 %v509 to i32
  %v512 = icmp eq i32 %v510, %v511
  store i1 %v512, ptr %v508, align 1
  br label %bb11
bb11:
  %v513 = load i1, ptr %v508, align 1
  br i1 %v513, label %bb12, label %bb13
bb12:
  %v514 = load ptr, ptr %v472, align 8
  %v515 = getelementptr inbounds %t32, ptr %v514, i32 0, i32 5
  %v516 = add i32 1, 0
  %v517 = icmp ne i32 %v516, 0
  store i1 %v517, ptr %v515, align 1
  br label %bb14
bb13:
  br label %bb14
bb14:
  br label %bb15
bb15:
  ret void
}

define weak void @"CL_FlappyEngine$IM_update$A_0"(ptr %v518, [2 x i64] %a519) {
bb0:
  %v520 = alloca ptr
  %v554 = alloca i32
  %v556 = alloca i32
  %v560 = alloca i32
  %v591 = alloca i32
  %v613 = alloca i32
  %v630 = alloca i1
  %v635 = alloca i32
  %v654 = alloca i32
  %v681 = alloca i32
  %sp519 = alloca [2 x i64], align 8
  store [2 x i64] %a519, ptr %sp519, align 8
  %v519 = load %t22, ptr %sp519, align 8
  %ca4.10.a1 = alloca [2 x i64], align 8
  %ca7.10.a1 = alloca [2 x i64], align 8
  %ca10.10.a1 = alloca [2 x i64], align 8
  %ca16.10.a1 = alloca [2 x i64], align 8
  %ca21.10.a1 = alloca [2 x i64], align 8
  %ca26.10.a1 = alloca [2 x i64], align 8
  %ca29.10.a1 = alloca [2 x i64], align 8
  %ca36.10.a1 = alloca [2 x i64], align 8
  %ca41.16.a1 = alloca [2 x i64], align 8
  store ptr %v518, ptr %v520, align 8
  %v521 = load ptr, ptr %v520, align 8
  %v522 = getelementptr inbounds %t32, ptr %v521, i32 0, i32 5
  %v523 = load i1, ptr %v522, align 1
  br i1 %v523, label %bb1, label %bb2
bb1:
  ret void
bb2:
  br label %bb3
bb3:
  %v524 = load ptr, ptr %v520, align 8
  %v525 = getelementptr inbounds %t32, ptr %v524, i32 0, i32 6
  %v526 = load ptr, ptr %v525, align 1
  %v527 = inttoptr i64 0 to ptr
  %v528 = icmp eq ptr %v526, %v527
  br i1 %v528, label %bb5, label %bb4
bb4:
  %v529 = getelementptr inbounds %t22, ptr @__tuzo_sel_fall, i32 0
  %v530 = load %t22, ptr %v529, align 8
  %v531 = getelementptr inbounds %t26, ptr %v526, i32 0, i32 0
  %v532 = load ptr, ptr %v531, align 1
  %v533 = getelementptr inbounds %t20, ptr %v532, i32 0, i32 3
  %v534 = load ptr, ptr %v533, align 1
  %v535 = bitcast ptr %v534 to ptr
  %v536 = getelementptr inbounds %t24, ptr %v535, i32 0, i32 332
  %v537 = load ptr, ptr %v536, align 1
  %v538 = bitcast ptr %v537 to ptr
  store [2 x i64] zeroinitializer, ptr %ca4.10.a1, align 8
  store %t22 %v530, ptr %ca4.10.a1, align 8
  %ca4.10.a1.v = load [2 x i64], ptr %ca4.10.a1, align 8
  call void %v538(ptr %v526, [2 x i64] %ca4.10.a1.v)
  br label %bb6
bb5:
  br label %bb6
bb6:
  %v539 = load ptr, ptr %v520, align 8
  %v540 = getelementptr inbounds %t32, ptr %v539, i32 0, i32 7
  %v541 = load ptr, ptr %v540, align 1
  %v542 = inttoptr i64 0 to ptr
  %v543 = icmp eq ptr %v541, %v542
  br i1 %v543, label %bb8, label %bb7
bb7:
  %v544 = getelementptr inbounds %t22, ptr @__tuzo_sel_moveLeft, i32 0
  %v545 = load %t22, ptr %v544, align 8
  %v546 = getelementptr inbounds %t30, ptr %v541, i32 0, i32 0
  %v547 = load ptr, ptr %v546, align 1
  %v548 = getelementptr inbounds %t20, ptr %v547, i32 0, i32 3
  %v549 = load ptr, ptr %v548, align 1
  %v550 = bitcast ptr %v549 to ptr
  %v551 = getelementptr inbounds %t24, ptr %v550, i32 0, i32 338
  %v552 = load ptr, ptr %v551, align 1
  %v553 = bitcast ptr %v552 to ptr
  store [2 x i64] zeroinitializer, ptr %ca7.10.a1, align 8
  store %t22 %v545, ptr %ca7.10.a1, align 8
  %ca7.10.a1.v = load [2 x i64], ptr %ca7.10.a1, align 8
  call void %v553(ptr %v541, [2 x i64] %ca7.10.a1.v)
  br label %bb9
bb8:
  br label %bb9
bb9:
  %v555 = add i32 6, 0
  store i32 %v555, ptr %v554, align 4
  %v557 = load ptr, ptr %v520, align 8
  %v558 = getelementptr inbounds %t32, ptr %v557, i32 0, i32 6
  %v559 = load ptr, ptr %v558, align 1
  %v561 = bitcast i32 0 to i32
  %v562 = inttoptr i64 0 to ptr
  %v563 = icmp eq ptr %v559, %v562
  br i1 %v563, label %bb11, label %bb10
bb10:
  %v564 = getelementptr inbounds %t22, ptr @__tuzo_sel_y, i32 0
  %v565 = load %t22, ptr %v564, align 8
  %v566 = getelementptr inbounds %t26, ptr %v559, i32 0, i32 0
  %v567 = load ptr, ptr %v566, align 1
  %v568 = getelementptr inbounds %t20, ptr %v567, i32 0, i32 3
  %v569 = load ptr, ptr %v568, align 1
  %v570 = bitcast ptr %v569 to ptr
  %v571 = getelementptr inbounds %t24, ptr %v570, i32 0, i32 344
  %v572 = load ptr, ptr %v571, align 1
  %v573 = bitcast ptr %v572 to ptr
  store [2 x i64] zeroinitializer, ptr %ca10.10.a1, align 8
  store %t22 %v565, ptr %ca10.10.a1, align 8
  %ca10.10.a1.v = load [2 x i64], ptr %ca10.10.a1, align 8
  %v574 = call i32 %v573(ptr %v559, [2 x i64] %ca10.10.a1.v)
  store i32 %v574, ptr %v560, align 4
  br label %bb12
bb11:
  store i32 %v561, ptr %v560, align 4
  br label %bb12
bb12:
  %v575 = load i32, ptr %v560, align 4
  store i32 %v575, ptr %v556, align 4
  %v576 = load i32, ptr %v556, align 4
  %v577 = load ptr, ptr %v520, align 8
  %v578 = getelementptr inbounds %t32, ptr %v577, i32 0, i32 3
  %v579 = load i32, ptr %v578, align 1
  %v580 = add i32 1, 0
  %v581 = sub nsw i32 %v579, %v580
  %v582 = icmp slt i32 %v576, %v581
  %v583 = icmp eq i1 %v582, false
  br i1 %v583, label %bb13, label %bb14
bb13:
  %v584 = load ptr, ptr %v520, align 8
  %v585 = getelementptr inbounds %t32, ptr %v584, i32 0, i32 5
  %v586 = add i32 1, 0
  %v587 = icmp ne i32 %v586, 0
  store i1 %v587, ptr %v585, align 1
  ret void
bb14:
  br label %bb15
bb15:
  %v588 = load ptr, ptr %v520, align 8
  %v589 = getelementptr inbounds %t32, ptr %v588, i32 0, i32 7
  %v590 = load ptr, ptr %v589, align 1
  %v592 = bitcast i32 0 to i32
  %v593 = inttoptr i64 0 to ptr
  %v594 = icmp eq ptr %v590, %v593
  br i1 %v594, label %bb17, label %bb16
bb16:
  %v595 = getelementptr inbounds %t22, ptr @__tuzo_sel_x, i32 0
  %v596 = load %t22, ptr %v595, align 8
  %v597 = getelementptr inbounds %t30, ptr %v590, i32 0, i32 0
  %v598 = load ptr, ptr %v597, align 1
  %v599 = getelementptr inbounds %t20, ptr %v598, i32 0, i32 3
  %v600 = load ptr, ptr %v599, align 1
  %v601 = bitcast ptr %v600 to ptr
  %v602 = getelementptr inbounds %t24, ptr %v601, i32 0, i32 343
  %v603 = load ptr, ptr %v602, align 1
  %v604 = bitcast ptr %v603 to ptr
  store [2 x i64] zeroinitializer, ptr %ca16.10.a1, align 8
  store %t22 %v596, ptr %ca16.10.a1, align 8
  %ca16.10.a1.v = load [2 x i64], ptr %ca16.10.a1, align 8
  %v605 = call i32 %v604(ptr %v590, [2 x i64] %ca16.10.a1.v)
  store i32 %v605, ptr %v591, align 4
  br label %bb18
bb17:
  store i32 %v592, ptr %v591, align 4
  br label %bb18
bb18:
  %v606 = load i32, ptr %v591, align 4
  %v607 = load i32, ptr %v554, align 4
  %v608 = icmp eq i32 %v606, %v607
  br i1 %v608, label %bb19, label %bb20
bb19:
  %v609 = load i32, ptr %v556, align 4
  %v610 = load ptr, ptr %v520, align 8
  %v611 = getelementptr inbounds %t32, ptr %v610, i32 0, i32 7
  %v612 = load ptr, ptr %v611, align 1
  %v614 = bitcast i32 0 to i32
  %v615 = inttoptr i64 0 to ptr
  %v616 = icmp eq ptr %v612, %v615
  br i1 %v616, label %bb22, label %bb21
bb20:
  br label %bb35
bb21:
  %v617 = getelementptr inbounds %t22, ptr @__tuzo_sel_gapY, i32 0
  %v618 = load %t22, ptr %v617, align 8
  %v619 = getelementptr inbounds %t30, ptr %v612, i32 0, i32 0
  %v620 = load ptr, ptr %v619, align 1
  %v621 = getelementptr inbounds %t20, ptr %v620, i32 0, i32 3
  %v622 = load ptr, ptr %v621, align 1
  %v623 = bitcast ptr %v622 to ptr
  %v624 = getelementptr inbounds %t24, ptr %v623, i32 0, i32 336
  %v625 = load ptr, ptr %v624, align 1
  %v626 = bitcast ptr %v625 to ptr
  store [2 x i64] zeroinitializer, ptr %ca21.10.a1, align 8
  store %t22 %v618, ptr %ca21.10.a1, align 8
  %ca21.10.a1.v = load [2 x i64], ptr %ca21.10.a1, align 8
  %v627 = call i32 %v626(ptr %v612, [2 x i64] %ca21.10.a1.v)
  store i32 %v627, ptr %v613, align 4
  br label %bb23
bb22:
  store i32 %v614, ptr %v613, align 4
  br label %bb23
bb23:
  %v628 = load i32, ptr %v613, align 4
  %v629 = icmp slt i32 %v609, %v628
  store i1 %v629, ptr %v630, align 1
  br i1 %v629, label %bb25, label %bb24
bb24:
  %v631 = load i32, ptr %v556, align 4
  %v632 = load ptr, ptr %v520, align 8
  %v633 = getelementptr inbounds %t32, ptr %v632, i32 0, i32 7
  %v634 = load ptr, ptr %v633, align 1
  %v636 = bitcast i32 0 to i32
  %v637 = inttoptr i64 0 to ptr
  %v638 = icmp eq ptr %v634, %v637
  br i1 %v638, label %bb27, label %bb26
bb25:
  %v673 = load i1, ptr %v630, align 1
  br i1 %v673, label %bb32, label %bb33
bb26:
  %v639 = getelementptr inbounds %t22, ptr @__tuzo_sel_gapY, i32 0
  %v640 = load %t22, ptr %v639, align 8
  %v641 = getelementptr inbounds %t30, ptr %v634, i32 0, i32 0
  %v642 = load ptr, ptr %v641, align 1
  %v643 = getelementptr inbounds %t20, ptr %v642, i32 0, i32 3
  %v644 = load ptr, ptr %v643, align 1
  %v645 = bitcast ptr %v644 to ptr
  %v646 = getelementptr inbounds %t24, ptr %v645, i32 0, i32 336
  %v647 = load ptr, ptr %v646, align 1
  %v648 = bitcast ptr %v647 to ptr
  store [2 x i64] zeroinitializer, ptr %ca26.10.a1, align 8
  store %t22 %v640, ptr %ca26.10.a1, align 8
  %ca26.10.a1.v = load [2 x i64], ptr %ca26.10.a1, align 8
  %v649 = call i32 %v648(ptr %v634, [2 x i64] %ca26.10.a1.v)
  store i32 %v649, ptr %v635, align 4
  br label %bb28
bb27:
  store i32 %v636, ptr %v635, align 4
  br label %bb28
bb28:
  %v650 = load i32, ptr %v635, align 4
  %v651 = load ptr, ptr %v520, align 8
  %v652 = getelementptr inbounds %t32, ptr %v651, i32 0, i32 7
  %v653 = load ptr, ptr %v652, align 1
  %v655 = bitcast i32 0 to i32
  %v656 = inttoptr i64 0 to ptr
  %v657 = icmp eq ptr %v653, %v656
  br i1 %v657, label %bb30, label %bb29
bb29:
  %v658 = getelementptr inbounds %t22, ptr @__tuzo_sel_gapHeight, i32 0
  %v659 = load %t22, ptr %v658, align 8
  %v660 = getelementptr inbounds %t30, ptr %v653, i32 0, i32 0
  %v661 = load ptr, ptr %v660, align 1
  %v662 = getelementptr inbounds %t20, ptr %v661, i32 0, i32 3
  %v663 = load ptr, ptr %v662, align 1
  %v664 = bitcast ptr %v663 to ptr
  %v665 = getelementptr inbounds %t24, ptr %v664, i32 0, i32 335
  %v666 = load ptr, ptr %v665, align 1
  %v667 = bitcast ptr %v666 to ptr
  store [2 x i64] zeroinitializer, ptr %ca29.10.a1, align 8
  store %t22 %v659, ptr %ca29.10.a1, align 8
  %ca29.10.a1.v = load [2 x i64], ptr %ca29.10.a1, align 8
  %v668 = call i32 %v667(ptr %v653, [2 x i64] %ca29.10.a1.v)
  store i32 %v668, ptr %v654, align 4
  br label %bb31
bb30:
  store i32 %v655, ptr %v654, align 4
  br label %bb31
bb31:
  %v669 = load i32, ptr %v654, align 4
  %v670 = add nsw i32 %v650, %v669
  %v671 = icmp slt i32 %v631, %v670
  %v672 = icmp eq i1 %v671, false
  store i1 %v672, ptr %v630, align 1
  br label %bb25
bb32:
  %v674 = load ptr, ptr %v520, align 8
  %v675 = getelementptr inbounds %t32, ptr %v674, i32 0, i32 5
  %v676 = add i32 1, 0
  %v677 = icmp ne i32 %v676, 0
  store i1 %v677, ptr %v675, align 1
  ret void
bb33:
  br label %bb34
bb34:
  br label %bb35
bb35:
  %v678 = load ptr, ptr %v520, align 8
  %v679 = getelementptr inbounds %t32, ptr %v678, i32 0, i32 7
  %v680 = load ptr, ptr %v679, align 1
  %v682 = bitcast i32 0 to i32
  %v683 = inttoptr i64 0 to ptr
  %v684 = icmp eq ptr %v680, %v683
  br i1 %v684, label %bb37, label %bb36
bb36:
  %v685 = getelementptr inbounds %t22, ptr @__tuzo_sel_x, i32 0
  %v686 = load %t22, ptr %v685, align 8
  %v687 = getelementptr inbounds %t30, ptr %v680, i32 0, i32 0
  %v688 = load ptr, ptr %v687, align 1
  %v689 = getelementptr inbounds %t20, ptr %v688, i32 0, i32 3
  %v690 = load ptr, ptr %v689, align 1
  %v691 = bitcast ptr %v690 to ptr
  %v692 = getelementptr inbounds %t24, ptr %v691, i32 0, i32 343
  %v693 = load ptr, ptr %v692, align 1
  %v694 = bitcast ptr %v693 to ptr
  store [2 x i64] zeroinitializer, ptr %ca36.10.a1, align 8
  store %t22 %v686, ptr %ca36.10.a1, align 8
  %ca36.10.a1.v = load [2 x i64], ptr %ca36.10.a1, align 8
  %v695 = call i32 %v694(ptr %v680, [2 x i64] %ca36.10.a1.v)
  store i32 %v695, ptr %v681, align 4
  br label %bb38
bb37:
  store i32 %v682, ptr %v681, align 4
  br label %bb38
bb38:
  %v696 = load i32, ptr %v681, align 4
  %v697 = add i32 1, 0
  %v698 = icmp slt i32 %v697, %v696
  %v699 = icmp eq i1 %v698, false
  br i1 %v699, label %bb39, label %bb40
bb39:
  %v700 = load ptr, ptr %v520, align 8
  %v701 = getelementptr inbounds %t32, ptr %v700, i32 0, i32 7
  %v702 = load ptr, ptr %v701, align 1
  %v703 = inttoptr i64 0 to ptr
  %v704 = icmp eq ptr %v702, %v703
  br i1 %v704, label %bb42, label %bb41
bb40:
  br label %bb44
bb41:
  %v705 = getelementptr inbounds %t22, ptr @__tuzo_sel_resetWithWidth_height_, i32 0
  %v706 = load %t22, ptr %v705, align 8
  %v707 = load ptr, ptr %v520, align 8
  %v708 = getelementptr inbounds %t32, ptr %v707, i32 0, i32 2
  %v709 = load i32, ptr %v708, align 1
  %v710 = load ptr, ptr %v520, align 8
  %v711 = getelementptr inbounds %t32, ptr %v710, i32 0, i32 3
  %v712 = load i32, ptr %v711, align 1
  %v713 = getelementptr inbounds %t30, ptr %v702, i32 0, i32 0
  %v714 = load ptr, ptr %v713, align 1
  %v715 = getelementptr inbounds %t20, ptr %v714, i32 0, i32 3
  %v716 = load ptr, ptr %v715, align 1
  %v717 = bitcast ptr %v716 to ptr
  %v718 = getelementptr inbounds %t24, ptr %v717, i32 0, i32 341
  %v719 = load ptr, ptr %v718, align 1
  %v720 = bitcast ptr %v719 to ptr
  store [2 x i64] zeroinitializer, ptr %ca41.16.a1, align 8
  store %t22 %v706, ptr %ca41.16.a1, align 8
  %ca41.16.a1.v = load [2 x i64], ptr %ca41.16.a1, align 8
  call void %v720(ptr %v702, [2 x i64] %ca41.16.a1.v, i32 %v709, i32 %v712)
  br label %bb43
bb42:
  br label %bb43
bb43:
  %v721 = load ptr, ptr %v520, align 8
  %v722 = getelementptr inbounds %t32, ptr %v721, i32 0, i32 4
  %v723 = load i32, ptr %v722, align 1
  %v724 = add i32 1, 0
  %v725 = add nsw i32 %v723, %v724
  store i32 %v725, ptr %v722, align 1
  br label %bb44
bb44:
  ret void
}

define weak void @"CL_FlappyEngine$IM_renderWithScoreBlock$A_1"(ptr %v726, [2 x i64] %a727, ptr %v728) {
bb0:
  %v729 = alloca ptr
  %v738 = alloca i32
  %v740 = alloca i32
  %v744 = alloca i32
  %v760 = alloca i32
  %v764 = alloca i32
  %v780 = alloca i32
  %v784 = alloca i32
  %v800 = alloca i32
  %v804 = alloca i32
  %v820 = alloca i32
  %v822 = alloca i32
  %v900 = alloca i32
  %v827 = alloca i1
  %v836 = alloca i1
  %v841 = alloca i1
  %v855 = alloca i1
  %v868 = alloca i1
  %sp727 = alloca [2 x i64], align 8
  store [2 x i64] %a727, ptr %sp727, align 8
  %v727 = load %t22, ptr %sp727, align 8
  %ca1.10.a1 = alloca [2 x i64], align 8
  %ca4.10.a1 = alloca [2 x i64], align 8
  %ca7.10.a1 = alloca [2 x i64], align 8
  %ca10.10.a1 = alloca [2 x i64], align 8
  store ptr %v726, ptr %v729, align 8
  %v730 = getelementptr inbounds [4 x i8], ptr @.g46, i64 0, i64 0
  %v731 = call i32 (ptr, ...) @printf(ptr %v730)
  %v732 = getelementptr inbounds [53 x i8], ptr @.g22, i64 0, i64 0
  %v733 = call i32 (ptr, ...) @printf(ptr %v732)
  %v734 = getelementptr inbounds [65 x i8], ptr @.g47, i64 0, i64 0
  %v735 = call i32 (ptr, ...) @printf(ptr %v734)
  %v736 = getelementptr inbounds [53 x i8], ptr @.g22, i64 0, i64 0
  %v737 = call i32 (ptr, ...) @printf(ptr %v736)
  %v739 = add i32 6, 0
  store i32 %v739, ptr %v738, align 4
  %v741 = load ptr, ptr %v729, align 8
  %v742 = getelementptr inbounds %t32, ptr %v741, i32 0, i32 6
  %v743 = load ptr, ptr %v742, align 1
  %v745 = bitcast i32 0 to i32
  %v746 = inttoptr i64 0 to ptr
  %v747 = icmp eq ptr %v743, %v746
  br i1 %v747, label %bb2, label %bb1
bb1:
  %v748 = getelementptr inbounds %t22, ptr @__tuzo_sel_y, i32 0
  %v749 = load %t22, ptr %v748, align 8
  %v750 = getelementptr inbounds %t26, ptr %v743, i32 0, i32 0
  %v751 = load ptr, ptr %v750, align 1
  %v752 = getelementptr inbounds %t20, ptr %v751, i32 0, i32 3
  %v753 = load ptr, ptr %v752, align 1
  %v754 = bitcast ptr %v753 to ptr
  %v755 = getelementptr inbounds %t24, ptr %v754, i32 0, i32 344
  %v756 = load ptr, ptr %v755, align 1
  %v757 = bitcast ptr %v756 to ptr
  store [2 x i64] zeroinitializer, ptr %ca1.10.a1, align 8
  store %t22 %v749, ptr %ca1.10.a1, align 8
  %ca1.10.a1.v = load [2 x i64], ptr %ca1.10.a1, align 8
  %v758 = call i32 %v757(ptr %v743, [2 x i64] %ca1.10.a1.v)
  store i32 %v758, ptr %v744, align 4
  br label %bb3
bb2:
  store i32 %v745, ptr %v744, align 4
  br label %bb3
bb3:
  %v759 = load i32, ptr %v744, align 4
  store i32 %v759, ptr %v740, align 4
  %v761 = load ptr, ptr %v729, align 8
  %v762 = getelementptr inbounds %t32, ptr %v761, i32 0, i32 7
  %v763 = load ptr, ptr %v762, align 1
  %v765 = bitcast i32 0 to i32
  %v766 = inttoptr i64 0 to ptr
  %v767 = icmp eq ptr %v763, %v766
  br i1 %v767, label %bb5, label %bb4
bb4:
  %v768 = getelementptr inbounds %t22, ptr @__tuzo_sel_x, i32 0
  %v769 = load %t22, ptr %v768, align 8
  %v770 = getelementptr inbounds %t30, ptr %v763, i32 0, i32 0
  %v771 = load ptr, ptr %v770, align 1
  %v772 = getelementptr inbounds %t20, ptr %v771, i32 0, i32 3
  %v773 = load ptr, ptr %v772, align 1
  %v774 = bitcast ptr %v773 to ptr
  %v775 = getelementptr inbounds %t24, ptr %v774, i32 0, i32 343
  %v776 = load ptr, ptr %v775, align 1
  %v777 = bitcast ptr %v776 to ptr
  store [2 x i64] zeroinitializer, ptr %ca4.10.a1, align 8
  store %t22 %v769, ptr %ca4.10.a1, align 8
  %ca4.10.a1.v = load [2 x i64], ptr %ca4.10.a1, align 8
  %v778 = call i32 %v777(ptr %v763, [2 x i64] %ca4.10.a1.v)
  store i32 %v778, ptr %v764, align 4
  br label %bb6
bb5:
  store i32 %v765, ptr %v764, align 4
  br label %bb6
bb6:
  %v779 = load i32, ptr %v764, align 4
  store i32 %v779, ptr %v760, align 4
  %v781 = load ptr, ptr %v729, align 8
  %v782 = getelementptr inbounds %t32, ptr %v781, i32 0, i32 7
  %v783 = load ptr, ptr %v782, align 1
  %v785 = bitcast i32 0 to i32
  %v786 = inttoptr i64 0 to ptr
  %v787 = icmp eq ptr %v783, %v786
  br i1 %v787, label %bb8, label %bb7
bb7:
  %v788 = getelementptr inbounds %t22, ptr @__tuzo_sel_gapY, i32 0
  %v789 = load %t22, ptr %v788, align 8
  %v790 = getelementptr inbounds %t30, ptr %v783, i32 0, i32 0
  %v791 = load ptr, ptr %v790, align 1
  %v792 = getelementptr inbounds %t20, ptr %v791, i32 0, i32 3
  %v793 = load ptr, ptr %v792, align 1
  %v794 = bitcast ptr %v793 to ptr
  %v795 = getelementptr inbounds %t24, ptr %v794, i32 0, i32 336
  %v796 = load ptr, ptr %v795, align 1
  %v797 = bitcast ptr %v796 to ptr
  store [2 x i64] zeroinitializer, ptr %ca7.10.a1, align 8
  store %t22 %v789, ptr %ca7.10.a1, align 8
  %ca7.10.a1.v = load [2 x i64], ptr %ca7.10.a1, align 8
  %v798 = call i32 %v797(ptr %v783, [2 x i64] %ca7.10.a1.v)
  store i32 %v798, ptr %v784, align 4
  br label %bb9
bb8:
  store i32 %v785, ptr %v784, align 4
  br label %bb9
bb9:
  %v799 = load i32, ptr %v784, align 4
  store i32 %v799, ptr %v780, align 4
  %v801 = load ptr, ptr %v729, align 8
  %v802 = getelementptr inbounds %t32, ptr %v801, i32 0, i32 7
  %v803 = load ptr, ptr %v802, align 1
  %v805 = bitcast i32 0 to i32
  %v806 = inttoptr i64 0 to ptr
  %v807 = icmp eq ptr %v803, %v806
  br i1 %v807, label %bb11, label %bb10
bb10:
  %v808 = getelementptr inbounds %t22, ptr @__tuzo_sel_gapHeight, i32 0
  %v809 = load %t22, ptr %v808, align 8
  %v810 = getelementptr inbounds %t30, ptr %v803, i32 0, i32 0
  %v811 = load ptr, ptr %v810, align 1
  %v812 = getelementptr inbounds %t20, ptr %v811, i32 0, i32 3
  %v813 = load ptr, ptr %v812, align 1
  %v814 = bitcast ptr %v813 to ptr
  %v815 = getelementptr inbounds %t24, ptr %v814, i32 0, i32 335
  %v816 = load ptr, ptr %v815, align 1
  %v817 = bitcast ptr %v816 to ptr
  store [2 x i64] zeroinitializer, ptr %ca10.10.a1, align 8
  store %t22 %v809, ptr %ca10.10.a1, align 8
  %ca10.10.a1.v = load [2 x i64], ptr %ca10.10.a1, align 8
  %v818 = call i32 %v817(ptr %v803, [2 x i64] %ca10.10.a1.v)
  store i32 %v818, ptr %v804, align 4
  br label %bb12
bb11:
  store i32 %v805, ptr %v804, align 4
  br label %bb12
bb12:
  %v819 = load i32, ptr %v804, align 4
  store i32 %v819, ptr %v800, align 4
  %v821 = add i32 0, 0
  store i32 %v821, ptr %v820, align 4
  br label %bb13
bb13:
  %v895 = load i32, ptr %v820, align 4
  %v896 = load ptr, ptr %v729, align 8
  %v897 = getelementptr inbounds %t32, ptr %v896, i32 0, i32 3
  %v898 = load i32, ptr %v897, align 1
  %v899 = icmp slt i32 %v895, %v898
  br i1 %v899, label %bb14, label %bb16
bb14:
  %v823 = add i32 0, 0
  store i32 %v823, ptr %v822, align 4
  br label %bb17
bb15:
  %v892 = load i32, ptr %v820, align 4
  %v893 = add i32 1, 0
  %v894 = add nsw i32 %v892, %v893
  store i32 %v894, ptr %v820, align 4
  br label %bb13
bb16:
  %v901 = load ptr, ptr %v729, align 8
  %v902 = getelementptr inbounds %t32, ptr %v901, i32 0, i32 4
  %v903 = load i32, ptr %v902, align 1
  %bc0.slot = getelementptr i8, ptr %v728, i64 16
  %bc0.invoke = load ptr, ptr %bc0.slot
  %v904 = call i32 %bc0.invoke(ptr %v728, i32 %v903)
  store i32 %v904, ptr %v900, align 4
  %v905 = getelementptr inbounds [56 x i8], ptr @.g53, i64 0, i64 0
  %v906 = load i32, ptr %v900, align 4
  %v907 = call i32 (ptr, ...) @printf(ptr %v905, i32 %v906)
  %v908 = getelementptr inbounds [53 x i8], ptr @.g22, i64 0, i64 0
  %v909 = call i32 (ptr, ...) @printf(ptr %v908)
  ret void
bb17:
  %v885 = load i32, ptr %v822, align 4
  %v886 = load ptr, ptr %v729, align 8
  %v887 = getelementptr inbounds %t32, ptr %v886, i32 0, i32 2
  %v888 = load i32, ptr %v887, align 1
  %v889 = icmp slt i32 %v885, %v888
  br i1 %v889, label %bb18, label %bb20
bb18:
  %v824 = load i32, ptr %v820, align 4
  %v825 = add i32 0, 0
  %v826 = icmp eq i32 %v824, %v825
  store i1 %v826, ptr %v827, align 1
  br i1 %v826, label %bb22, label %bb21
bb19:
  %v882 = load i32, ptr %v822, align 4
  %v883 = add i32 1, 0
  %v884 = add nsw i32 %v882, %v883
  store i32 %v884, ptr %v822, align 4
  br label %bb17
bb20:
  %v890 = getelementptr inbounds [2 x i8], ptr @.g52, i64 0, i64 0
  %v891 = call i32 (ptr, ...) @printf(ptr %v890)
  br label %bb15
bb21:
  %v828 = load i32, ptr %v820, align 4
  %v829 = load ptr, ptr %v729, align 8
  %v830 = getelementptr inbounds %t32, ptr %v829, i32 0, i32 3
  %v831 = load i32, ptr %v830, align 1
  %v832 = add i32 1, 0
  %v833 = sub nsw i32 %v831, %v832
  %v834 = icmp eq i32 %v828, %v833
  store i1 %v834, ptr %v827, align 1
  br label %bb22
bb22:
  %v835 = load i1, ptr %v827, align 1
  store i1 %v835, ptr %v836, align 1
  br i1 %v835, label %bb24, label %bb23
bb23:
  %v837 = load i32, ptr %v822, align 4
  %v838 = add i32 0, 0
  %v839 = icmp eq i32 %v837, %v838
  store i1 %v839, ptr %v836, align 1
  br label %bb24
bb24:
  %v840 = load i1, ptr %v836, align 1
  store i1 %v840, ptr %v841, align 1
  br i1 %v840, label %bb26, label %bb25
bb25:
  %v842 = load i32, ptr %v822, align 4
  %v843 = load ptr, ptr %v729, align 8
  %v844 = getelementptr inbounds %t32, ptr %v843, i32 0, i32 2
  %v845 = load i32, ptr %v844, align 1
  %v846 = add i32 1, 0
  %v847 = sub nsw i32 %v845, %v846
  %v848 = icmp eq i32 %v842, %v847
  store i1 %v848, ptr %v841, align 1
  br label %bb26
bb26:
  %v849 = load i1, ptr %v841, align 1
  br i1 %v849, label %bb27, label %bb28
bb27:
  %v850 = getelementptr inbounds [2 x i8], ptr @.g48, i64 0, i64 0
  %v851 = call i32 (ptr, ...) @printf(ptr %v850)
  br label %bb42
bb28:
  %v852 = load i32, ptr %v820, align 4
  %v853 = load i32, ptr %v740, align 4
  %v854 = icmp eq i32 %v852, %v853
  store i1 %v854, ptr %v855, align 1
  br i1 %v854, label %bb29, label %bb30
bb29:
  %v856 = load i32, ptr %v822, align 4
  %v857 = load i32, ptr %v738, align 4
  %v858 = icmp eq i32 %v856, %v857
  store i1 %v858, ptr %v855, align 1
  br label %bb30
bb30:
  %v859 = load i1, ptr %v855, align 1
  br i1 %v859, label %bb31, label %bb32
bb31:
  %v860 = getelementptr inbounds [2 x i8], ptr @.g49, i64 0, i64 0
  %v861 = call i32 (ptr, ...) @printf(ptr %v860)
  br label %bb41
bb32:
  %v862 = load i32, ptr %v822, align 4
  %v863 = load i32, ptr %v760, align 4
  %v864 = icmp eq i32 %v862, %v863
  br i1 %v864, label %bb33, label %bb34
bb33:
  %v865 = load i32, ptr %v820, align 4
  %v866 = load i32, ptr %v780, align 4
  %v867 = icmp slt i32 %v865, %v866
  store i1 %v867, ptr %v868, align 1
  br i1 %v867, label %bb36, label %bb35
bb34:
  %v880 = getelementptr inbounds [2 x i8], ptr @.g51, i64 0, i64 0
  %v881 = call i32 (ptr, ...) @printf(ptr %v880)
  br label %bb40
bb35:
  %v869 = load i32, ptr %v820, align 4
  %v870 = load i32, ptr %v780, align 4
  %v871 = load i32, ptr %v800, align 4
  %v872 = add nsw i32 %v870, %v871
  %v873 = icmp slt i32 %v869, %v872
  %v874 = icmp eq i1 %v873, false
  store i1 %v874, ptr %v868, align 1
  br label %bb36
bb36:
  %v875 = load i1, ptr %v868, align 1
  br i1 %v875, label %bb37, label %bb38
bb37:
  %v876 = getelementptr inbounds [2 x i8], ptr @.g50, i64 0, i64 0
  %v877 = call i32 (ptr, ...) @printf(ptr %v876)
  br label %bb39
bb38:
  %v878 = getelementptr inbounds [2 x i8], ptr @.g51, i64 0, i64 0
  %v879 = call i32 (ptr, ...) @printf(ptr %v878)
  br label %bb39
bb39:
  br label %bb40
bb40:
  br label %bb41
bb41:
  br label %bb42
bb42:
  br label %bb19
}

define weak void @"CL_FlappyEngine$IM_dealloc$A_0"(ptr %v910, [2 x i64] %a911) {
bb0:
  %v912 = alloca ptr
  %sp911 = alloca [2 x i64], align 8
  store [2 x i64] %a911, ptr %sp911, align 8
  %v911 = load %t22, ptr %sp911, align 8
  %ca3.10.a1 = alloca [2 x i64], align 8
  %ca9.10.a1 = alloca [2 x i64], align 8
  %ca12.4.a1 = alloca [2 x i64], align 8
  store ptr %v910, ptr %v912, align 8
  %v913 = load ptr, ptr %v912, align 8
  %v914 = getelementptr inbounds %t32, ptr %v913, i32 0, i32 6
  %v915 = load ptr, ptr %v914, align 1
  %v916 = inttoptr i64 0 to ptr
  %v917 = icmp eq ptr %v915, %v916
  %v918 = icmp eq i1 %v917, false
  br i1 %v918, label %bb1, label %bb2
bb1:
  %v919 = load ptr, ptr %v912, align 8
  %v920 = getelementptr inbounds %t32, ptr %v919, i32 0, i32 6
  %v921 = load ptr, ptr %v920, align 1
  %v922 = bitcast ptr %v921 to ptr
  %v923 = inttoptr i64 0 to ptr
  %v924 = icmp eq ptr %v922, %v923
  br i1 %v924, label %bb4, label %bb3
bb2:
  br label %bb6
bb3:
  %v925 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v926 = load %t22, ptr %v925, align 8
  %v927 = getelementptr inbounds %t28, ptr %v922, i32 0, i32 0
  %v928 = load ptr, ptr %v927, align 1
  %v929 = getelementptr inbounds %t20, ptr %v928, i32 0, i32 3
  %v930 = load ptr, ptr %v929, align 1
  %v931 = bitcast ptr %v930 to ptr
  %v932 = getelementptr inbounds %t24, ptr %v931, i32 0, i32 232
  %v933 = load ptr, ptr %v932, align 1
  %v934 = bitcast ptr %v933 to ptr
  store [2 x i64] zeroinitializer, ptr %ca3.10.a1, align 8
  store %t22 %v926, ptr %ca3.10.a1, align 8
  %ca3.10.a1.v = load [2 x i64], ptr %ca3.10.a1, align 8
  call void %v934(ptr %v922, [2 x i64] %ca3.10.a1.v)
  br label %bb5
bb4:
  br label %bb5
bb5:
  br label %bb6
bb6:
  %v935 = load ptr, ptr %v912, align 8
  %v936 = getelementptr inbounds %t32, ptr %v935, i32 0, i32 7
  %v937 = load ptr, ptr %v936, align 1
  %v938 = inttoptr i64 0 to ptr
  %v939 = icmp eq ptr %v937, %v938
  %v940 = icmp eq i1 %v939, false
  br i1 %v940, label %bb7, label %bb8
bb7:
  %v941 = load ptr, ptr %v912, align 8
  %v942 = getelementptr inbounds %t32, ptr %v941, i32 0, i32 7
  %v943 = load ptr, ptr %v942, align 1
  %v944 = bitcast ptr %v943 to ptr
  %v945 = inttoptr i64 0 to ptr
  %v946 = icmp eq ptr %v944, %v945
  br i1 %v946, label %bb10, label %bb9
bb8:
  br label %bb12
bb9:
  %v947 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v948 = load %t22, ptr %v947, align 8
  %v949 = getelementptr inbounds %t28, ptr %v944, i32 0, i32 0
  %v950 = load ptr, ptr %v949, align 1
  %v951 = getelementptr inbounds %t20, ptr %v950, i32 0, i32 3
  %v952 = load ptr, ptr %v951, align 1
  %v953 = bitcast ptr %v952 to ptr
  %v954 = getelementptr inbounds %t24, ptr %v953, i32 0, i32 232
  %v955 = load ptr, ptr %v954, align 1
  %v956 = bitcast ptr %v955 to ptr
  store [2 x i64] zeroinitializer, ptr %ca9.10.a1, align 8
  store %t22 %v948, ptr %ca9.10.a1, align 8
  %ca9.10.a1.v = load [2 x i64], ptr %ca9.10.a1, align 8
  call void %v956(ptr %v944, [2 x i64] %ca9.10.a1.v)
  br label %bb11
bb10:
  br label %bb11
bb11:
  br label %bb12
bb12:
  %v957 = load ptr, ptr %v912, align 8
  %v958 = bitcast ptr %v957 to ptr
  %v959 = getelementptr inbounds %t22, ptr @__tuzo_sel_dealloc, i32 0
  %v960 = load %t22, ptr %v959, align 8
  store [2 x i64] zeroinitializer, ptr %ca12.4.a1, align 8
  store %t22 %v960, ptr %ca12.4.a1, align 8
  %ca12.4.a1.v = load [2 x i64], ptr %ca12.4.a1, align 8
  call void @"CL_NPObject$IM_dealloc$A_0"(ptr %v958, [2 x i64] %ca12.4.a1.v)
  ret void
}

define internal void @disableRawMode() {
bb0:
  %v0 = add i32 0, 0
  %v1 = add i32 2, 0
  %v2 = getelementptr inbounds %t38, ptr @orig_termios, i32 0
  %v3 = call i32 @tcsetattr(i32 %v0, i32 %v1, ptr %v2)
  %v4 = getelementptr inbounds [7 x i8], ptr @.g1, i64 0, i64 0
  %v5 = call i32 (ptr, ...) @printf(ptr %v4)
  %v6 = getelementptr inbounds ptr, ptr @__stdoutp, i32 0
  %v7 = load ptr, ptr %v6, align 8
  %v8 = call i32 @fflush(ptr %v7)
  ret void
}

define internal void @enableRawMode() {
bb0:
  %v14 = alloca %t38
  %v9 = add i32 0, 0
  %v10 = getelementptr inbounds %t38, ptr @orig_termios, i32 0
  %v11 = call i32 @tcgetattr(i32 %v9, ptr %v10)
  %v13 = call i32 @atexit(ptr @disableRawMode)
  %v15 = getelementptr inbounds %t38, ptr @orig_termios, i32 0
  %v16 = load %t38, ptr %v15, align 8
  store %t38 %v16, ptr %v14, align 8
  %v17 = getelementptr inbounds %t38, ptr %v14, i32 0, i32 3
  %v18 = load i64, ptr %v17, align 8
  %v19 = add i32 8, 0
  %v20 = add i32 256, 0
  %v21 = or i32 %v19, %v20
  %v22 = xor i32 %v21, -1
  %v23 = sext i32 %v22 to i64
  %v24 = and i64 %v18, %v23
  store i64 %v24, ptr %v17, align 8
  %v25 = add i32 0, 0
  %v26 = add i32 2, 0
  %v27 = call i32 @tcsetattr(i32 %v25, i32 %v26, ptr %v14)
  %v28 = getelementptr inbounds [7 x i8], ptr @.g3, i64 0, i64 0
  %v29 = call i32 (ptr, ...) @printf(ptr %v28)
  %v30 = getelementptr inbounds ptr, ptr @__stdoutp, i32 0
  %v31 = load ptr, ptr %v30, align 8
  %v32 = call i32 @fflush(ptr %v31)
  ret void
}

define internal i32 @kbhit() {
bb0:
  %v33 = alloca %t54
  %v39 = alloca %t59
  %v34 = getelementptr inbounds %t54, ptr %v33, i32 0, i32 0
  %v35 = add i32 0, 0
  %v36 = sext i32 %v35 to i64
  store i64 %v36, ptr %v34, align 8
  %v37 = getelementptr inbounds %t54, ptr %v33, i32 0, i32 1
  %v38 = add i32 150000, 0
  store i32 %v38, ptr %v37, align 8
  %v40 = bitcast ptr %v39 to ptr
  %v41 = add i64 128, 0
  %v42 = trunc i32 0 to i8
  call void @"llvm.memset.p0.i64"(ptr %v40, i8 %v42, i64 %v41, i1 false)
  %v81 = add i32 0, 0
  call void @"__tuzo_header_inline.__darwin_fd_set"(i32 %v81, ptr %v39)
  %v82 = add i32 0, 0
  %v83 = add i32 1, 0
  %v84 = add nsw i32 %v82, %v83
  %v85 = add i32 0, 0
  %v86 = inttoptr i64 0 to ptr
  %v87 = bitcast ptr %v86 to ptr
  %v88 = add i32 0, 0
  %v89 = inttoptr i64 0 to ptr
  %v90 = bitcast ptr %v89 to ptr
  %v91 = call i32 @select(i32 %v84, ptr %v39, ptr %v87, ptr %v90, ptr %v33)
  ret i32 %v91
}

define i32 @main() {
bb0:
  %v100 = alloca ptr
  %v106 = alloca ptr
  %v125 = alloca i32
  %v127 = alloca ptr
  %v135 = alloca %t75
  %v202 = alloca i1
  %v165 = alloca i8
  %ca0.20.a1 = alloca [2 x i64], align 8
  %ca1.12.a1 = alloca [2 x i64], align 8
  %ca8.11.a1 = alloca [2 x i64], align 8
  %ca15.11.a1 = alloca [2 x i64], align 8
  %ca20.10.a1 = alloca [2 x i64], align 8
  %ca23.10.a1 = alloca [2 x i64], align 8
  %ca28.10.a1 = alloca [2 x i64], align 8
  %v92 = call ptr @tuzo_autoreleasepool_push()
  %v93 = add i32 0, 0
  %v94 = inttoptr i64 0 to ptr
  %v95 = bitcast ptr %v94 to ptr
  %v96 = call i64 @time(ptr %v95)
  %v97 = trunc i64 %v96 to i32
  call void @srand(i32 %v97)
  call void @enableRawMode()
  %v98 = getelementptr inbounds [8 x i8], ptr @.g4, i64 0, i64 0
  %v99 = call i32 (ptr, ...) @printf(ptr %v98)
  %v101 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_FlappyEngine", i32 0
  %v102 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v103 = load %t22, ptr %v102, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.20.a1, align 8
  store %t22 %v103, ptr %ca0.20.a1, align 8
  %ca0.20.a1.v = load [2 x i64], ptr %ca0.20.a1, align 8
  %v104 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v101, [2 x i64] %ca0.20.a1.v)
  %v105 = bitcast ptr %v104 to ptr
  %v107 = inttoptr i64 0 to ptr
  %v108 = inttoptr i64 0 to ptr
  %v109 = icmp eq ptr %v105, %v108
  br i1 %v109, label %bb2, label %bb1
bb1:
  %v110 = getelementptr inbounds %t22, ptr @__tuzo_sel_initWithWidth_height_, i32 0
  %v111 = load %t22, ptr %v110, align 8
  %v112 = add i32 32, 0
  %v113 = add i32 16, 0
  %v114 = getelementptr inbounds %t32, ptr %v105, i32 0, i32 0
  %v115 = load ptr, ptr %v114, align 1
  %v116 = getelementptr inbounds %t20, ptr %v115, i32 0, i32 3
  %v117 = load ptr, ptr %v116, align 1
  %v118 = bitcast ptr %v117 to ptr
  %v119 = getelementptr inbounds %t24, ptr %v118, i32 0, i32 337
  %v120 = load ptr, ptr %v119, align 1
  %v121 = bitcast ptr %v120 to ptr
  store [2 x i64] zeroinitializer, ptr %ca1.12.a1, align 8
  store %t22 %v111, ptr %ca1.12.a1, align 8
  %ca1.12.a1.v = load [2 x i64], ptr %ca1.12.a1, align 8
  %v122 = call ptr %v121(ptr %v105, [2 x i64] %ca1.12.a1.v, i32 %v112, i32 %v113)
  store ptr %v122, ptr %v106, align 8
  br label %bb3
bb2:
  store ptr %v107, ptr %v106, align 8
  br label %bb3
bb3:
  %v123 = load ptr, ptr %v106, align 8
  %v124 = bitcast ptr %v123 to ptr
  store ptr %v124, ptr %v100
  %v126 = add i32 100, 0
  store i32 %v126, ptr %v125, align 4
  %v134 = load i32, ptr %v125, align 4
  %v136 = getelementptr inbounds ptr, ptr @_NSConcreteStackBlock, i32 0
  %v137 = bitcast ptr %v136 to ptr
  %v138 = getelementptr inbounds %t75, ptr %v135, i32 0, i32 0
  store ptr %v137, ptr %v138, align 8
  %v139 = getelementptr inbounds %t75, ptr %v135, i32 0, i32 1
  store i32 0, ptr %v139, align 8
  %v140 = getelementptr inbounds %t75, ptr %v135, i32 0, i32 2
  store i32 0, ptr %v140, align 4
  %v142 = bitcast ptr @__tuzo_block_invoke_0 to ptr
  %v143 = getelementptr inbounds %t75, ptr %v135, i32 0, i32 3
  store ptr %v142, ptr %v143, align 8
  %v144 = getelementptr inbounds %t74, ptr @__tuzo_block_descriptor_0, i32 0
  %v145 = bitcast ptr %v144 to ptr
  %v146 = getelementptr inbounds %t75, ptr %v135, i32 0, i32 4
  store ptr %v145, ptr %v146, align 8
  %v147 = getelementptr inbounds %t75, ptr %v135, i32 0, i32 5
  store i32 %v134, ptr %v147, align 8
  %v148 = bitcast ptr %v135 to ptr
  store ptr %v148, ptr %v127, align 8
  br label %bb4
bb4:
  %v201 = load ptr, ptr %v100, align 8
  %v203 = inttoptr i64 0 to ptr
  %v204 = icmp eq ptr %v201, %v203
  br i1 %v204, label %bb24, label %bb23
bb5:
  %v149 = load ptr, ptr %v100, align 8
  %v150 = inttoptr i64 0 to ptr
  %v151 = icmp eq ptr %v149, %v150
  br i1 %v151, label %bb9, label %bb8
bb6:
  unreachable
bb7:
  call void @disableRawMode()
  %v218 = getelementptr inbounds [54 x i8], ptr @.g20, i64 0, i64 0
  %v219 = call i32 (ptr, ...) @printf(ptr %v218)
  %v220 = getelementptr inbounds [53 x i8], ptr @.g21, i64 0, i64 0
  %v221 = call i32 (ptr, ...) @printf(ptr %v220)
  %v222 = getelementptr inbounds [53 x i8], ptr @.g22, i64 0, i64 0
  %v223 = call i32 (ptr, ...) @printf(ptr %v222)
  %v224 = getelementptr inbounds [91 x i8], ptr @.g23, i64 0, i64 0
  %v225 = call i32 (ptr, ...) @printf(ptr %v224)
  %v226 = getelementptr inbounds [53 x i8], ptr @.g22, i64 0, i64 0
  %v227 = call i32 (ptr, ...) @printf(ptr %v226)
  %v228 = load ptr, ptr %v100, align 8
  %v229 = inttoptr i64 0 to ptr
  %v230 = icmp eq ptr %v228, %v229
  %v231 = icmp eq i1 %v230, false
  br i1 %v231, label %bb26, label %bb27
bb8:
  %v152 = getelementptr inbounds %t22, ptr @__tuzo_sel_renderWithScoreBlock_, i32 0
  %v153 = load %t22, ptr %v152, align 8
  %v154 = load ptr, ptr %v127, align 8
  %v155 = getelementptr inbounds %t32, ptr %v149, i32 0, i32 0
  %v156 = load ptr, ptr %v155, align 1
  %v157 = getelementptr inbounds %t20, ptr %v156, i32 0, i32 3
  %v158 = load ptr, ptr %v157, align 1
  %v159 = bitcast ptr %v158 to ptr
  %v160 = getelementptr inbounds %t24, ptr %v159, i32 0, i32 340
  %v161 = load ptr, ptr %v160, align 1
  %v162 = bitcast ptr %v161 to ptr
  store [2 x i64] zeroinitializer, ptr %ca8.11.a1, align 8
  store %t22 %v153, ptr %ca8.11.a1, align 8
  %ca8.11.a1.v = load [2 x i64], ptr %ca8.11.a1, align 8
  call void %v162(ptr %v149, [2 x i64] %ca8.11.a1.v, ptr %v154)
  br label %bb10
bb9:
  br label %bb10
bb10:
  %v163 = call i32 @kbhit()
  %v164 = icmp ne i32 %v163, 0
  br i1 %v164, label %bb11, label %bb12
bb11:
  %v166 = add i32 0, 0
  %v167 = bitcast ptr %v165 to ptr
  %v168 = add i32 1, 0
  %v169 = sext i32 %v168 to i64
  %v170 = call i64 @read(i32 %v166, ptr %v167, i64 %v169)
  %v171 = add i32 1, 0
  %v172 = sext i32 %v171 to i64
  %v173 = icmp eq i64 %v170, %v172
  br i1 %v173, label %bb13, label %bb14
bb12:
  br label %bb19
bb13:
  %v174 = load ptr, ptr %v100, align 8
  %v175 = inttoptr i64 0 to ptr
  %v176 = icmp eq ptr %v174, %v175
  br i1 %v176, label %bb16, label %bb15
bb14:
  br label %bb18
bb15:
  %v177 = getelementptr inbounds %t22, ptr @__tuzo_sel_processInfut_, i32 0
  %v178 = load %t22, ptr %v177, align 8
  %v179 = load i8, ptr %v165, align 1
  %v180 = getelementptr inbounds %t32, ptr %v174, i32 0, i32 0
  %v181 = load ptr, ptr %v180, align 1
  %v182 = getelementptr inbounds %t20, ptr %v181, i32 0, i32 3
  %v183 = load ptr, ptr %v182, align 1
  %v184 = bitcast ptr %v183 to ptr
  %v185 = getelementptr inbounds %t24, ptr %v184, i32 0, i32 339
  %v186 = load ptr, ptr %v185, align 1
  %v187 = bitcast ptr %v186 to ptr
  store [2 x i64] zeroinitializer, ptr %ca15.11.a1, align 8
  store %t22 %v178, ptr %ca15.11.a1, align 8
  %ca15.11.a1.v = load [2 x i64], ptr %ca15.11.a1, align 8
  call void %v187(ptr %v174, [2 x i64] %ca15.11.a1.v, i8 %v179)
  br label %bb17
bb16:
  br label %bb17
bb17:
  br label %bb18
bb18:
  br label %bb19
bb19:
  %v188 = load ptr, ptr %v100, align 8
  %v189 = inttoptr i64 0 to ptr
  %v190 = icmp eq ptr %v188, %v189
  br i1 %v190, label %bb21, label %bb20
bb20:
  %v191 = getelementptr inbounds %t22, ptr @__tuzo_sel_update, i32 0
  %v192 = load %t22, ptr %v191, align 8
  %v193 = getelementptr inbounds %t32, ptr %v188, i32 0, i32 0
  %v194 = load ptr, ptr %v193, align 1
  %v195 = getelementptr inbounds %t20, ptr %v194, i32 0, i32 3
  %v196 = load ptr, ptr %v195, align 1
  %v197 = bitcast ptr %v196 to ptr
  %v198 = getelementptr inbounds %t24, ptr %v197, i32 0, i32 342
  %v199 = load ptr, ptr %v198, align 1
  %v200 = bitcast ptr %v199 to ptr
  store [2 x i64] zeroinitializer, ptr %ca20.10.a1, align 8
  store %t22 %v192, ptr %ca20.10.a1, align 8
  %ca20.10.a1.v = load [2 x i64], ptr %ca20.10.a1, align 8
  call void %v200(ptr %v188, [2 x i64] %ca20.10.a1.v)
  br label %bb22
bb21:
  br label %bb22
bb22:
  br label %bb4
bb23:
  %v205 = getelementptr inbounds %t22, ptr @__tuzo_sel_gameOver, i32 0
  %v206 = load %t22, ptr %v205, align 8
  %v207 = getelementptr inbounds %t32, ptr %v201, i32 0, i32 0
  %v208 = load ptr, ptr %v207, align 1
  %v209 = getelementptr inbounds %t20, ptr %v208, i32 0, i32 3
  %v210 = load ptr, ptr %v209, align 1
  %v211 = bitcast ptr %v210 to ptr
  %v212 = getelementptr inbounds %t24, ptr %v211, i32 0, i32 334
  %v213 = load ptr, ptr %v212, align 1
  %v214 = bitcast ptr %v213 to ptr
  store [2 x i64] zeroinitializer, ptr %ca23.10.a1, align 8
  store %t22 %v206, ptr %ca23.10.a1, align 8
  %ca23.10.a1.v = load [2 x i64], ptr %ca23.10.a1, align 8
  %v215 = call i1 %v214(ptr %v201, [2 x i64] %ca23.10.a1.v)
  store i1 %v215, ptr %v202, align 1
  br label %bb25
bb24:
  store i1 false, ptr %v202, align 1
  br label %bb25
bb25:
  %v216 = load i1, ptr %v202, align 1
  %v217 = icmp eq i1 %v216, false
  br i1 %v217, label %bb5, label %bb7
bb26:
  %v232 = load ptr, ptr %v100, align 8
  %v233 = bitcast ptr %v232 to ptr
  %v234 = inttoptr i64 0 to ptr
  %v235 = icmp eq ptr %v233, %v234
  br i1 %v235, label %bb29, label %bb28
bb27:
  br label %bb31
bb28:
  %v236 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v237 = load %t22, ptr %v236, align 8
  %v238 = getelementptr inbounds %t28, ptr %v233, i32 0, i32 0
  %v239 = load ptr, ptr %v238, align 1
  %v240 = getelementptr inbounds %t20, ptr %v239, i32 0, i32 3
  %v241 = load ptr, ptr %v240, align 1
  %v242 = bitcast ptr %v241 to ptr
  %v243 = getelementptr inbounds %t24, ptr %v242, i32 0, i32 232
  %v244 = load ptr, ptr %v243, align 1
  %v245 = bitcast ptr %v244 to ptr
  store [2 x i64] zeroinitializer, ptr %ca28.10.a1, align 8
  store %t22 %v237, ptr %ca28.10.a1, align 8
  %ca28.10.a1.v = load [2 x i64], ptr %ca28.10.a1, align 8
  call void %v245(ptr %v233, [2 x i64] %ca28.10.a1.v)
  br label %bb30
bb29:
  br label %bb30
bb30:
  br label %bb31
bb31:
  %arc.old.31.0 = load ptr, ptr %v100
  call void @tuzo_release(ptr %arc.old.31.0)
  call void @tuzo_autoreleasepool_pop(ptr %v92)
  %v246 = add i32 0, 0
  ret i32 %v246
}

declare i32 @tuzo_np_bigint_compare(ptr, ptr)
declare ptr @tuzo_np_bigint_multiply_small(ptr, i32)
declare i32 @tcsetattr(i32, i32, ptr)
declare i32 @printf(ptr, ...)
declare i32 @fflush(ptr)
declare i32 @tcgetattr(i32, ptr)
declare i32 @atexit(ptr)
declare void @"llvm.memset.p0.i64"(ptr, i8, i64, i1)
define internal void @"__tuzo_header_inline.__darwin_fd_set"(i32 %v43, ptr %v44) {
bb0:
  %v56 = bitcast ptr %v44 to ptr
  %v57 = call i32 @"__tuzo_header_inline.__darwin_check_fd_set"(i32 %v43, ptr %v56)
  %v58 = icmp ne i32 %v57, 0
  br i1 %v58, label %bb1, label %bb2
bb1:
  %v59 = getelementptr inbounds %t59, ptr %v44, i32 0, i32 0
  %v60 = getelementptr inbounds [32 x i32], ptr %v59, i64 0, i64 0
  %v61 = sext i32 %v43 to i64
  %v62 = add i64 4, 0
  %v63 = add i32 8, 0
  %v64 = sext i32 %v63 to i64
  %v65 = mul i64 %v62, %v64
  %v66 = udiv i64 %v61, %v65
  %v67 = trunc i64 %v66 to i32
  %v68 = getelementptr inbounds i32, ptr %v60, i32 %v67
  %v69 = load i32, ptr %v68, align 1
  %v70 = add i32 1, 0
  %v71 = sext i32 %v70 to i64
  %v72 = sext i32 %v43 to i64
  %v73 = add i64 4, 0
  %v74 = add i32 8, 0
  %v75 = sext i32 %v74 to i64
  %v76 = mul i64 %v73, %v75
  %v77 = urem i64 %v72, %v76
  %v78 = shl i64 %v71, %v77
  %v79 = trunc i64 %v78 to i32
  %v80 = or i32 %v69, %v79
  store i32 %v80, ptr %v68, align 1
  br label %bb3
bb2:
  br label %bb3
bb3:
  ret void
}

define internal i32 @"__tuzo_header_inline.__darwin_check_fd_set"(i32 %v45, ptr %v46) {
bb0:
  %v48 = ptrtoint ptr @__darwin_check_fd_set_overflow to i64
  %v49 = add i32 0, 0
  %v50 = sext i32 %v49 to i64
  %v51 = icmp eq i64 %v48, %v50
  %v52 = icmp eq i1 %v51, false
  br i1 %v52, label %bb1, label %bb2
bb1:
  %v53 = add i32 0, 0
  %v54 = call i32 @__darwin_check_fd_set_overflow(i32 %v45, ptr %v46, i32 %v53)
  ret i32 %v54
bb2:
  %v55 = add i32 1, 0
  ret i32 %v55
}

declare i32 @__darwin_check_fd_set_overflow(i32, ptr, i32)
declare i32 @select(i32, ptr, ptr, ptr, ptr)
declare ptr @tuzo_autoreleasepool_push()
declare void @tuzo_autoreleasepool_pop(ptr)
declare void @srand(i32)
declare i64 @time(ptr)
declare ptr @"CL_NPObject$CM_alloc$A_0"(ptr, [2 x i64])
define internal i32 @__tuzo_block_invoke_0(ptr %v128, i32 %v129) {
bb0:
  %v130 = getelementptr inbounds i8, ptr %v128, i32 32
  %v131 = bitcast ptr %v130 to ptr
  %v132 = load i32, ptr %v131, align 1
  %v133 = mul nsw i32 %v129, %v132
  ret i32 %v133
}

declare i64 @read(i32, ptr, i64)
declare ptr @"CL_NPObject$IM_init$A_0"(ptr, [2 x i64])
declare i32 @rand()
declare void @"CL_NPObject$IM_dealloc$A_0"(ptr, [2 x i64])
declare ptr @"CL_tuzo_root$IM_description$A_0"(ptr, [2 x i64])
declare i1 @"CL_tuzo_root$IM_isEqual$A_1"(ptr, [2 x i64], ptr)
declare i1 @"CL_tuzo_root$IM_isKindOfClass$A_1"(ptr, [2 x i64], ptr)
declare i1 @"CL_tuzo_root$IM_isKindOf$A_1"(ptr, [2 x i64], ptr)
declare void @"CL_NPObject$IM_release$A_0"(ptr, [2 x i64])
declare ptr @"CL_NPObject$IM_retain$A_0"(ptr, [2 x i64])
