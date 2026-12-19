target triple = "arm64-apple-macosx27.2.0"

%t20 = type { ptr, ptr, i64, ptr, ptr, ptr, i32, ptr, ptr, ptr }
%t22 = type { ptr, i32 }
%t24 = type { i64, i64, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr }
%t26 = type { ptr, i32, [9 x i8], i32, i32, i8, i1, i8, [64 x i8] }
%t30 = type { ptr, i32 }
%t33 = type { ptr, i32 }
%t36 = type { i64, i64, i64, i64, [20 x i8], i64, i64 }
%t39 = type { ptr, i32 }
%t48 = type { ptr, i32, i32, i16, i16, %t39, i32, ptr, ptr, ptr, ptr, ptr, %t39, ptr, i32, [3 x i8], [1 x i8], %t39, i32, i64 }
%t52 = type { i64, i32 }
%t57 = type { [32 x i32] }
%t72 = type { i64, i64 }
%t73 = type { ptr, i32, i32, ptr, ptr, i32, i32 }
%t86 = type { ptr, i32 }
declare void @tuzo_release(ptr)

@orig_termios = internal global %t36 zeroinitializer
@.g1 = private unnamed_addr constant [7 x i8] c"\1B\5B\3F\32\35\68\00"
@__stdoutp = external global ptr
@.g3 = private unnamed_addr constant [7 x i8] c"\1B\5B\3F\32\35\6C\00"
@.g4 = private unnamed_addr constant [8 x i8] c"\1B\5B\32\4A\1B\5B\48\00"
@"TUZO_CLASS_$_TicTacToeEngine" = global %t20 { ptr @.g47, ptr @"TUZO_CLASS_$_NPObject", i64 104, ptr @"TUZO_VTABLE_$_TicTacToeEngine", ptr null, ptr null, i32 0, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null }
@.g6 = private unnamed_addr constant [6 x i8] c"\61\6C\6C\6F\63\00"
@__tuzo_sel_alloc = internal global %t22 { ptr @.g6, i32 -1162757354 }
@.g8 = private unnamed_addr constant [5 x i8] c"\69\6E\69\74\00"
@__tuzo_sel_init = internal global %t22 { ptr @.g8, i32 380752755 }
@.g10 = private unnamed_addr constant [80 x i8] c"\20\E3\80\90\E8\B5\9B\E4\BA\8B\E4\B8\AD\E5\BF\83\E3\80\91\E6\88\98\E5\B1\80\20\23\25\64\20\E7\BB\93\E6\9D\9F\E3\80\82\E5\B9\B3\E5\B1\80\E6\97\A0\E9\A2\9D\E5\A4\96\E5\A5\96\E5\8A\B1\E3\80\82\E5\86\8D\E6\8E\A5\E5\86\8D\E5\8E\89\EF\BC\81\0A\00"
@.g11 = private unnamed_addr constant [87 x i8] c"\20\E3\80\90\E8\B5\9B\E4\BA\8B\E4\B8\AD\E5\BF\83\E3\80\91\E6\88\98\E5\B1\80\20\23\25\64\20\E5\AE\8C\E7\BE\8E\E9\97\AD\E5\B9\95\EF\BC\81\E8\83\9C\E5\88\A9\E8\80\85\E5\B0\86\E7\8B\AC\E4\BA\AB\20\25\64\20\E7\82\B9\E5\A4\A9\E6\A2\AF\E7\A7\AF\E5\88\86\EF\BC\81\0A\00"
@__tuzo_block_descriptor_0 = internal global %t72 { i64 0, i64 40 }
@_NSConcreteStackBlock = external global ptr
@.g14 = private unnamed_addr constant [7 x i8] c"\72\65\6E\64\65\72\00"
@__tuzo_sel_render = internal global %t22 { ptr @.g14, i32 -285640179 }
@.g16 = private unnamed_addr constant [14 x i8] c"\70\72\6F\63\65\73\73\49\6E\66\75\74\3A\00"
@__tuzo_sel_processInfut_ = internal global %t22 { ptr @.g16, i32 -2000962562 }
@.g18 = private unnamed_addr constant [28 x i8] c"\75\70\64\61\74\65\41\6E\64\43\68\65\63\6B\57\69\6E\57\69\74\68\42\6C\6F\63\6B\3A\00"
@__tuzo_sel_updateAndCheckWinWithBlock_ = internal global %t22 { ptr @.g18, i32 -1095013498 }
@.g20 = private unnamed_addr constant [9 x i8] c"\67\61\6D\65\4F\76\65\72\00"
@__tuzo_sel_gameOver = internal global %t22 { ptr @.g20, i32 -1870162115 }
@.g22 = private unnamed_addr constant [54 x i8] c"\0A\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\0A\00"
@.g23 = private unnamed_addr constant [53 x i8] c"\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\54\48\41\4E\4B\20\59\4F\55\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\0A\00"
@.g24 = private unnamed_addr constant [53 x i8] c"\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\3D\0A\00"
@.g25 = private unnamed_addr constant [84 x i8] c"\20\F0\9F\8F\81\20\E7\BB\88\E7\AB\AF\E6\A3\8B\E5\B1\80\E7\BB\93\E6\9D\9F\E3\80\82\4D\69\63\72\69\74\20\E8\AF\AD\E8\A8\80\E9\AB\98\E7\BA\A7\E9\97\AD\E5\8C\85\E4\B8\8E\E4\B8\80\E7\BB\B4\E6\98\A0\E5\B0\84\E6\B5\8B\E8\AF\95\E5\AE\8C\E6\AF\95\EF\BC\81\0A\00"
@.g26 = private unnamed_addr constant [8 x i8] c"\72\65\6C\65\61\73\65\00"
@__tuzo_sel_release = internal global %t22 { ptr @.g26, i32 272019070 }
@.g28 = private unnamed_addr constant [66 x i8] c"\E6\B8\B8\E6\88\8F\E5\BC\80\E5\A7\8B\EF\BC\81\E8\AF\B7\E4\BD\BF\E7\94\A8\20\57\41\53\44\20\E7\A7\BB\E5\8A\A8\E5\85\89\E6\A0\87\EF\BC\8C\5B\E7\A9\BA\E6\A0\BC\E9\94\AE\5D\E8\90\BD\E5\AD\90\E3\80\82\00"
@.g29 = private unnamed_addr constant [45 x i8] c"\E7\8E\A9\E5\AE\B6\20\25\63\20\E6\88\90\E5\8A\9F\E5\9C\A8\E6\A3\8B\E7\9B\98\20\28\25\64\2C\20\25\64\29\20\E8\90\BD\E5\AD\90\EF\BC\81\00"
@.g30 = private unnamed_addr constant [71 x i8] c"\E2\9A\A0\EF\B8\8F\20\E8\AD\A6\E5\91\8A\EF\BC\9A\E8\AF\A5\E4\BD\8D\E7\BD\AE\E5\B7\B2\E6\9C\89\E6\A3\8B\E5\AD\90\EF\BC\8C\E8\AF\B7\E7\A7\BB\E5\8A\A8\E5\85\89\E6\A0\87\E5\8F\A6\E9\80\89\E6\A0\BC\E5\AD\90\EF\BC\81\00"
@.g31 = private unnamed_addr constant [4 x i8] c"\1B\5B\48\00"
@.g32 = private unnamed_addr constant [63 x i8] c"\20\20\20\20\20\20\20\20\20\E2\9D\8C\20\E2\AD\95\20\4D\49\43\52\49\54\20\E7\BB\88\E7\AB\AF\E6\99\BA\E8\83\BD\E4\BA\95\E5\AD\97\E6\A3\8B\20\28\54\69\63\2D\54\61\63\2D\54\6F\65\29\20\20\0A\00"
@.g33 = private unnamed_addr constant [72 x i8] c"\20\20\E6\93\8D\E4\BD\9C\E8\AF\B4\E6\98\8E\3A\20\57\41\53\44\20\E7\A7\BB\E5\8A\A8\E9\80\89\E4\B8\AD\E6\A1\86\20\7C\20\5B\E7\A9\BA\E6\A0\BC\E9\94\AE\5D\20\E8\90\BD\E5\AD\90\20\7C\20\51\20\E9\80\80\E5\87\BA\20\0A\0A\00"
@.g34 = private unnamed_addr constant [18 x i8] c"\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\00"
@.g35 = private unnamed_addr constant [5 x i8] c"\5B\25\63\5D\00"
@.g36 = private unnamed_addr constant [4 x i8] c"\20\2E\20\00"
@.g37 = private unnamed_addr constant [5 x i8] c"\20\25\63\20\00"
@.g38 = private unnamed_addr constant [2 x i8] c"\7C\00"
@.g39 = private unnamed_addr constant [2 x i8] c"\0A\00"
@.g40 = private unnamed_addr constant [30 x i8] c"\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\20\2D\2D\2D\2B\2D\2D\2D\2B\2D\2D\2D\0A\00"
@.g41 = private unnamed_addr constant [54 x i8] c"\0A\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\2D\0A\00"
@.g42 = private unnamed_addr constant [61 x i8] c"\20\F0\9F\93\A2\20\E5\BD\93\E5\89\8D\E6\88\98\E5\B1\80\EF\BC\9A\E8\BD\AE\E5\88\B0\E3\80\90\20\E7\8E\A9\E5\AE\B6\20\25\63\20\E3\80\91\E8\BF\90\E7\AD\B9\E5\B8\B7\E5\B9\84\EF\BC\81\0A\00"
@.g43 = private unnamed_addr constant [75 x i8] c"\20\F0\9F\A4\9D\20\E6\88\98\E5\B1\80\E7\BB\93\E6\9E\9C\EF\BC\9A\E6\A3\8B\E9\80\A2\E5\AF\B9\E6\89\8B\EF\BC\8C\E4\B8\8D\E5\88\86\E4\BC\AF\E4\BB\B2\EF\BC\81\E6\9C\AC\E5\B1\80\E5\B9\B3\E5\B1\80\20\28\44\72\61\77\29\EF\BC\81\0A\00"
@.g44 = private unnamed_addr constant [76 x i8] c"\20\F0\9F\8E\89\20\E6\88\98\E5\B1\80\E7\BB\93\E6\9E\9C\EF\BC\9A\E5\A4\A7\E8\8E\B7\E5\85\A8\E8\83\9C\EF\BC\81\E6\81\AD\E5\96\9C\E3\80\90\20\E7\8E\A9\E5\AE\B6\20\25\63\20\E3\80\91\E6\96\A9\E8\8E\B7\E8\83\9C\E5\88\A9\EF\BC\81\0A\00"
@.g45 = private unnamed_addr constant [24 x i8] c"\20\F0\9F\93\9C\20\E6\A3\8B\E5\B1\80\E6\92\AD\E6\8A\A5\3A\20\25\73\0A\00"
@"TUZO_VTABLE_$_TicTacToeEngine" = global %t24 { i64 0, i64 0, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_dealloc$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_description$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_TicTacToeEngine$IM_init$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_tuzo_root$IM_isEqual$A_1", ptr null, ptr null, ptr @"CL_tuzo_root$IM_isKindOfClass$A_1", ptr @"CL_tuzo_root$IM_isKindOf$A_1", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_release$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_NPObject$IM_retain$A_0", ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr null, ptr @"CL_TicTacToeEngine$IM_gameOver$A_0", ptr @"CL_TicTacToeEngine$IM_processInfut$A_1", ptr @"CL_TicTacToeEngine$IM_render$A_0", ptr @"CL_TicTacToeEngine$IM_updateAndCheckWinWithBlock$A_1", ptr @"CL_TicTacToeEngine$IM_winner$A_0" }
@.g47 = private unnamed_addr constant [16 x i8] c"\54\69\63\54\61\63\54\6F\65\45\6E\67\69\6E\65\00"
@"TUZO_CLASS_$_NPObject" = external global %t20

define weak ptr @"CL_TicTacToeEngine$IM_init$A_0"(ptr %v280, [2 x i64] %a281) {
bb0:
  %v282 = alloca ptr
  %v293 = alloca i32
  %sp281 = alloca [2 x i64], align 8
  store [2 x i64] %a281, ptr %sp281, align 8
  %v281 = load %t22, ptr %sp281, align 8
  %ca0.7.a1 = alloca [2 x i64], align 8
  store ptr %v280, ptr %v282, align 8
  %v283 = load ptr, ptr %v282, align 8
  %v284 = bitcast ptr %v283 to ptr
  %v285 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v286 = load %t22, ptr %v285, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.7.a1, align 8
  store %t22 %v286, ptr %ca0.7.a1, align 8
  %ca0.7.a1.v = load [2 x i64], ptr %ca0.7.a1, align 8
  %v287 = call ptr @"CL_NPObject$IM_init$A_0"(ptr %v284, [2 x i64] %ca0.7.a1.v)
  %v288 = bitcast ptr %v287 to ptr
  store ptr %v288, ptr %v282, align 8
  %v289 = load ptr, ptr %v282, align 8
  %v290 = inttoptr i64 0 to ptr
  %v291 = icmp eq ptr %v289, %v290
  %v292 = icmp eq i1 %v291, false
  br i1 %v292, label %bb1, label %bb2
bb1:
  %v294 = add i32 0, 0
  store i32 %v294, ptr %v293, align 4
  br label %bb3
bb2:
  br label %bb7
bb3:
  %v306 = load i32, ptr %v293, align 4
  %v307 = add i32 9, 0
  %v308 = icmp slt i32 %v306, %v307
  br i1 %v308, label %bb4, label %bb6
bb4:
  %v295 = load ptr, ptr %v282, align 8
  %v296 = getelementptr inbounds %t26, ptr %v295, i32 0, i32 2
  %v297 = getelementptr inbounds [9 x i8], ptr %v296, i64 0, i64 0
  %v298 = load i32, ptr %v293, align 4
  %v299 = bitcast i32 %v298 to i32
  %v300 = getelementptr inbounds i8, ptr %v297, i32 %v299
  %v301 = add i32 32, 0
  %v302 = trunc i32 %v301 to i8
  store i8 %v302, ptr %v300, align 1
  br label %bb5
bb5:
  %v303 = load i32, ptr %v293, align 4
  %v304 = add i32 1, 0
  %v305 = add nsw i32 %v303, %v304
  store i32 %v305, ptr %v293, align 4
  br label %bb3
bb6:
  %v309 = load ptr, ptr %v282, align 8
  %v310 = getelementptr inbounds %t26, ptr %v309, i32 0, i32 3
  %v311 = add i32 1, 0
  store i32 %v311, ptr %v310, align 1
  %v312 = load ptr, ptr %v282, align 8
  %v313 = getelementptr inbounds %t26, ptr %v312, i32 0, i32 4
  %v314 = add i32 1, 0
  store i32 %v314, ptr %v313, align 1
  %v315 = load ptr, ptr %v282, align 8
  %v316 = getelementptr inbounds %t26, ptr %v315, i32 0, i32 5
  %v317 = add i32 88, 0
  %v318 = trunc i32 %v317 to i8
  store i8 %v318, ptr %v316, align 1
  %v319 = load ptr, ptr %v282, align 8
  %v320 = getelementptr inbounds %t26, ptr %v319, i32 0, i32 6
  %v321 = add i32 0, 0
  %v322 = icmp ne i32 %v321, 0
  store i1 %v322, ptr %v320, align 1
  %v323 = load ptr, ptr %v282, align 8
  %v324 = getelementptr inbounds %t26, ptr %v323, i32 0, i32 7
  %v325 = add i32 32, 0
  %v326 = trunc i32 %v325 to i8
  store i8 %v326, ptr %v324, align 1
  %v327 = load ptr, ptr %v282, align 8
  %v328 = getelementptr inbounds %t26, ptr %v327, i32 0, i32 8
  %v329 = getelementptr inbounds [64 x i8], ptr %v328, i64 0, i64 0
  %v330 = getelementptr inbounds [66 x i8], ptr @.g28, i64 0, i64 0
  %v331 = call ptr @strcpy(ptr %v329, ptr %v330)
  br label %bb7
bb7:
  %v332 = load ptr, ptr %v282, align 8
  %v333 = bitcast ptr %v332 to ptr
  ret ptr %v333
}

define weak i1 @"CL_TicTacToeEngine$IM_gameOver$A_0"(ptr %v334, [2 x i64] %a335) {
bb0:
  %v336 = alloca ptr
  %sp335 = alloca [2 x i64], align 8
  store [2 x i64] %a335, ptr %sp335, align 8
  %v335 = load %t22, ptr %sp335, align 8
  store ptr %v334, ptr %v336, align 8
  %v337 = load ptr, ptr %v336, align 8
  %v338 = getelementptr inbounds %t26, ptr %v337, i32 0, i32 6
  %v339 = load i1, ptr %v338, align 1
  ret i1 %v339
}

define weak i8 @"CL_TicTacToeEngine$IM_winner$A_0"(ptr %v340, [2 x i64] %a341) {
bb0:
  %v342 = alloca ptr
  %sp341 = alloca [2 x i64], align 8
  store [2 x i64] %a341, ptr %sp341, align 8
  %v341 = load %t22, ptr %sp341, align 8
  store ptr %v340, ptr %v342, align 8
  %v343 = load ptr, ptr %v342, align 8
  %v344 = getelementptr inbounds %t26, ptr %v343, i32 0, i32 7
  %v345 = load i8, ptr %v344, align 1
  ret i8 %v345
}

define weak void @"CL_TicTacToeEngine$IM_processInfut$A_1"(ptr %v346, [2 x i64] %a347, i8 %v348) {
bb0:
  %v349 = alloca ptr
  %v357 = alloca i1
  %v377 = alloca i1
  %v397 = alloca i1
  %v417 = alloca i1
  %v437 = alloca i32
  %v497 = alloca i32
  %sp347 = alloca [2 x i64], align 8
  store [2 x i64] %a347, ptr %sp347, align 8
  %v347 = load %t22, ptr %sp347, align 8
  store ptr %v346, ptr %v349, align 8
  %v350 = load ptr, ptr %v349, align 8
  %v351 = getelementptr inbounds %t26, ptr %v350, i32 0, i32 6
  %v352 = load i1, ptr %v351, align 1
  br i1 %v352, label %bb1, label %bb2
bb1:
  ret void
bb2:
  br label %bb3
bb3:
  %v353 = add i8 119, 0
  %v354 = sext i8 %v348 to i32
  %v355 = sext i8 %v353 to i32
  %v356 = icmp eq i32 %v354, %v355
  store i1 %v356, ptr %v357, align 1
  br i1 %v356, label %bb5, label %bb4
bb4:
  %v358 = add i8 87, 0
  %v359 = sext i8 %v348 to i32
  %v360 = sext i8 %v358 to i32
  %v361 = icmp eq i32 %v359, %v360
  store i1 %v361, ptr %v357, align 1
  br label %bb5
bb5:
  %v362 = load i1, ptr %v357, align 1
  br i1 %v362, label %bb6, label %bb7
bb6:
  %v363 = load ptr, ptr %v349, align 8
  %v364 = getelementptr inbounds %t26, ptr %v363, i32 0, i32 4
  %v365 = load i32, ptr %v364, align 1
  %v366 = add i32 0, 0
  %v367 = icmp slt i32 %v366, %v365
  br i1 %v367, label %bb8, label %bb9
bb7:
  %v373 = add i8 115, 0
  %v374 = sext i8 %v348 to i32
  %v375 = sext i8 %v373 to i32
  %v376 = icmp eq i32 %v374, %v375
  store i1 %v376, ptr %v377, align 1
  br i1 %v376, label %bb12, label %bb11
bb8:
  %v368 = load ptr, ptr %v349, align 8
  %v369 = getelementptr inbounds %t26, ptr %v368, i32 0, i32 4
  %v370 = load i32, ptr %v369, align 1
  %v371 = add i32 1, 0
  %v372 = sub nsw i32 %v370, %v371
  store i32 %v372, ptr %v369, align 1
  br label %bb10
bb9:
  br label %bb10
bb10:
  br label %bb44
bb11:
  %v378 = add i8 83, 0
  %v379 = sext i8 %v348 to i32
  %v380 = sext i8 %v378 to i32
  %v381 = icmp eq i32 %v379, %v380
  store i1 %v381, ptr %v377, align 1
  br label %bb12
bb12:
  %v382 = load i1, ptr %v377, align 1
  br i1 %v382, label %bb13, label %bb14
bb13:
  %v383 = load ptr, ptr %v349, align 8
  %v384 = getelementptr inbounds %t26, ptr %v383, i32 0, i32 4
  %v385 = load i32, ptr %v384, align 1
  %v386 = add i32 2, 0
  %v387 = icmp slt i32 %v385, %v386
  br i1 %v387, label %bb15, label %bb16
bb14:
  %v393 = add i8 97, 0
  %v394 = sext i8 %v348 to i32
  %v395 = sext i8 %v393 to i32
  %v396 = icmp eq i32 %v394, %v395
  store i1 %v396, ptr %v397, align 1
  br i1 %v396, label %bb19, label %bb18
bb15:
  %v388 = load ptr, ptr %v349, align 8
  %v389 = getelementptr inbounds %t26, ptr %v388, i32 0, i32 4
  %v390 = load i32, ptr %v389, align 1
  %v391 = add i32 1, 0
  %v392 = add nsw i32 %v390, %v391
  store i32 %v392, ptr %v389, align 1
  br label %bb17
bb16:
  br label %bb17
bb17:
  br label %bb43
bb18:
  %v398 = add i8 65, 0
  %v399 = sext i8 %v348 to i32
  %v400 = sext i8 %v398 to i32
  %v401 = icmp eq i32 %v399, %v400
  store i1 %v401, ptr %v397, align 1
  br label %bb19
bb19:
  %v402 = load i1, ptr %v397, align 1
  br i1 %v402, label %bb20, label %bb21
bb20:
  %v403 = load ptr, ptr %v349, align 8
  %v404 = getelementptr inbounds %t26, ptr %v403, i32 0, i32 3
  %v405 = load i32, ptr %v404, align 1
  %v406 = add i32 0, 0
  %v407 = icmp slt i32 %v406, %v405
  br i1 %v407, label %bb22, label %bb23
bb21:
  %v413 = add i8 100, 0
  %v414 = sext i8 %v348 to i32
  %v415 = sext i8 %v413 to i32
  %v416 = icmp eq i32 %v414, %v415
  store i1 %v416, ptr %v417, align 1
  br i1 %v416, label %bb26, label %bb25
bb22:
  %v408 = load ptr, ptr %v349, align 8
  %v409 = getelementptr inbounds %t26, ptr %v408, i32 0, i32 3
  %v410 = load i32, ptr %v409, align 1
  %v411 = add i32 1, 0
  %v412 = sub nsw i32 %v410, %v411
  store i32 %v412, ptr %v409, align 1
  br label %bb24
bb23:
  br label %bb24
bb24:
  br label %bb42
bb25:
  %v418 = add i8 68, 0
  %v419 = sext i8 %v348 to i32
  %v420 = sext i8 %v418 to i32
  %v421 = icmp eq i32 %v419, %v420
  store i1 %v421, ptr %v417, align 1
  br label %bb26
bb26:
  %v422 = load i1, ptr %v417, align 1
  br i1 %v422, label %bb27, label %bb28
bb27:
  %v423 = load ptr, ptr %v349, align 8
  %v424 = getelementptr inbounds %t26, ptr %v423, i32 0, i32 3
  %v425 = load i32, ptr %v424, align 1
  %v426 = add i32 2, 0
  %v427 = icmp slt i32 %v425, %v426
  br i1 %v427, label %bb29, label %bb30
bb28:
  %v433 = add i8 32, 0
  %v434 = sext i8 %v348 to i32
  %v435 = sext i8 %v433 to i32
  %v436 = icmp eq i32 %v434, %v435
  br i1 %v436, label %bb32, label %bb33
bb29:
  %v428 = load ptr, ptr %v349, align 8
  %v429 = getelementptr inbounds %t26, ptr %v428, i32 0, i32 3
  %v430 = load i32, ptr %v429, align 1
  %v431 = add i32 1, 0
  %v432 = add nsw i32 %v430, %v431
  store i32 %v432, ptr %v429, align 1
  br label %bb31
bb30:
  br label %bb31
bb31:
  br label %bb41
bb32:
  %v438 = load ptr, ptr %v349, align 8
  %v439 = getelementptr inbounds %t26, ptr %v438, i32 0, i32 4
  %v440 = load i32, ptr %v439, align 1
  %v441 = add i32 3, 0
  %v442 = mul nsw i32 %v440, %v441
  %v443 = load ptr, ptr %v349, align 8
  %v444 = getelementptr inbounds %t26, ptr %v443, i32 0, i32 3
  %v445 = load i32, ptr %v444, align 1
  %v446 = add nsw i32 %v442, %v445
  store i32 %v446, ptr %v437, align 4
  %v447 = load ptr, ptr %v349, align 8
  %v448 = getelementptr inbounds %t26, ptr %v447, i32 0, i32 2
  %v449 = getelementptr inbounds [9 x i8], ptr %v448, i64 0, i64 0
  %v450 = load i32, ptr %v437, align 4
  %v451 = bitcast i32 %v450 to i32
  %v452 = getelementptr inbounds i8, ptr %v449, i32 %v451
  %v453 = load i8, ptr %v452, align 1
  %v454 = add i8 32, 0
  %v455 = sext i8 %v453 to i32
  %v456 = sext i8 %v454 to i32
  %v457 = icmp eq i32 %v455, %v456
  br i1 %v457, label %bb34, label %bb35
bb33:
  br label %bb40
bb34:
  %v458 = load ptr, ptr %v349, align 8
  %v459 = getelementptr inbounds %t26, ptr %v458, i32 0, i32 2
  %v460 = getelementptr inbounds [9 x i8], ptr %v459, i64 0, i64 0
  %v461 = load i32, ptr %v437, align 4
  %v462 = bitcast i32 %v461 to i32
  %v463 = getelementptr inbounds i8, ptr %v460, i32 %v462
  %v464 = load ptr, ptr %v349, align 8
  %v465 = getelementptr inbounds %t26, ptr %v464, i32 0, i32 5
  %v466 = load i8, ptr %v465, align 1
  store i8 %v466, ptr %v463, align 1
  %v467 = load ptr, ptr %v349, align 8
  %v468 = getelementptr inbounds %t26, ptr %v467, i32 0, i32 8
  %v469 = getelementptr inbounds [64 x i8], ptr %v468, i64 0, i64 0
  %v470 = add i64 64, 0
  %v471 = getelementptr inbounds [45 x i8], ptr @.g29, i64 0, i64 0
  %v472 = load ptr, ptr %v349, align 8
  %v473 = getelementptr inbounds %t26, ptr %v472, i32 0, i32 5
  %v474 = load i8, ptr %v473, align 1
  %v475 = sext i8 %v474 to i32
  %v476 = load ptr, ptr %v349, align 8
  %v477 = getelementptr inbounds %t26, ptr %v476, i32 0, i32 3
  %v478 = load i32, ptr %v477, align 1
  %v479 = add i32 1, 0
  %v480 = add nsw i32 %v478, %v479
  %v481 = load ptr, ptr %v349, align 8
  %v482 = getelementptr inbounds %t26, ptr %v481, i32 0, i32 4
  %v483 = load i32, ptr %v482, align 1
  %v484 = add i32 1, 0
  %v485 = add nsw i32 %v483, %v484
  %v486 = call i32 (ptr, i64, ptr, ...) @snprintf(ptr %v469, i64 %v470, ptr %v471, i32 %v475, i32 %v480, i32 %v485)
  %v487 = load ptr, ptr %v349, align 8
  %v488 = getelementptr inbounds %t26, ptr %v487, i32 0, i32 5
  %v489 = load ptr, ptr %v349, align 8
  %v490 = getelementptr inbounds %t26, ptr %v489, i32 0, i32 5
  %v491 = load i8, ptr %v490, align 1
  %v492 = add i32 88, 0
  %v493 = sext i8 %v491 to i32
  %v494 = icmp eq i32 %v493, %v492
  br i1 %v494, label %bb36, label %bb37
bb35:
  %v500 = load ptr, ptr %v349, align 8
  %v501 = getelementptr inbounds %t26, ptr %v500, i32 0, i32 8
  %v502 = getelementptr inbounds [64 x i8], ptr %v501, i64 0, i64 0
  %v503 = getelementptr inbounds [71 x i8], ptr @.g30, i64 0, i64 0
  %v504 = call ptr @strcpy(ptr %v502, ptr %v503)
  br label %bb39
bb36:
  %v495 = add i32 79, 0
  store i32 %v495, ptr %v497, align 4
  br label %bb38
bb37:
  %v496 = add i32 88, 0
  store i32 %v496, ptr %v497, align 4
  br label %bb38
bb38:
  %v498 = load i32, ptr %v497, align 4
  %v499 = trunc i32 %v498 to i8
  store i8 %v499, ptr %v488, align 1
  br label %bb39
bb39:
  br label %bb40
bb40:
  br label %bb41
bb41:
  br label %bb42
bb42:
  br label %bb43
bb43:
  br label %bb44
bb44:
  ret void
}

define weak void @"CL_TicTacToeEngine$IM_updateAndCheckWinWithBlock$A_1"(ptr %v505, [2 x i64] %a506, ptr %v507) {
bb0:
  %v508 = alloca ptr
  %v512 = alloca i8
  %v514 = alloca i32
  %v530 = alloca i1
  %v595 = alloca i32
  %v555 = alloca i1
  %v609 = alloca i1
  %v676 = alloca i1
  %v630 = alloca i1
  %v695 = alloca i1
  %v733 = alloca i1
  %v752 = alloca i1
  %v794 = alloca i1
  %v797 = alloca i32
  %sp506 = alloca [2 x i64], align 8
  store [2 x i64] %a506, ptr %sp506, align 8
  %v506 = load %t22, ptr %sp506, align 8
  store ptr %v505, ptr %v508, align 8
  %v509 = load ptr, ptr %v508, align 8
  %v510 = getelementptr inbounds %t26, ptr %v509, i32 0, i32 6
  %v511 = load i1, ptr %v510, align 1
  br i1 %v511, label %bb1, label %bb2
bb1:
  ret void
bb2:
  br label %bb3
bb3:
  %v513 = add i8 32, 0
  store i8 %v513, ptr %v512, align 1
  %v515 = add i32 0, 0
  store i32 %v515, ptr %v514, align 4
  br label %bb4
bb4:
  %v592 = load i32, ptr %v514, align 4
  %v593 = add i32 3, 0
  %v594 = icmp slt i32 %v592, %v593
  br i1 %v594, label %bb5, label %bb7
bb5:
  %v516 = load ptr, ptr %v508, align 8
  %v517 = getelementptr inbounds %t26, ptr %v516, i32 0, i32 2
  %v518 = getelementptr inbounds [9 x i8], ptr %v517, i64 0, i64 0
  %v519 = load i32, ptr %v514, align 4
  %v520 = add i32 3, 0
  %v521 = mul nsw i32 %v519, %v520
  %v522 = bitcast i32 %v521 to i32
  %v523 = getelementptr inbounds i8, ptr %v518, i32 %v522
  %v524 = load i8, ptr %v523, align 1
  %v525 = add i8 32, 0
  %v526 = sext i8 %v524 to i32
  %v527 = sext i8 %v525 to i32
  %v528 = icmp eq i32 %v526, %v527
  %v529 = icmp eq i1 %v528, false
  store i1 %v529, ptr %v530, align 1
  br i1 %v529, label %bb8, label %bb9
bb6:
  %v589 = load i32, ptr %v514, align 4
  %v590 = add i32 1, 0
  %v591 = add nsw i32 %v589, %v590
  store i32 %v591, ptr %v514, align 4
  br label %bb4
bb7:
  %v596 = add i32 0, 0
  store i32 %v596, ptr %v595, align 4
  br label %bb15
bb8:
  %v531 = load ptr, ptr %v508, align 8
  %v532 = getelementptr inbounds %t26, ptr %v531, i32 0, i32 2
  %v533 = getelementptr inbounds [9 x i8], ptr %v532, i64 0, i64 0
  %v534 = load i32, ptr %v514, align 4
  %v535 = add i32 3, 0
  %v536 = mul nsw i32 %v534, %v535
  %v537 = bitcast i32 %v536 to i32
  %v538 = getelementptr inbounds i8, ptr %v533, i32 %v537
  %v539 = load i8, ptr %v538, align 1
  %v540 = load ptr, ptr %v508, align 8
  %v541 = getelementptr inbounds %t26, ptr %v540, i32 0, i32 2
  %v542 = getelementptr inbounds [9 x i8], ptr %v541, i64 0, i64 0
  %v543 = load i32, ptr %v514, align 4
  %v544 = add i32 3, 0
  %v545 = mul nsw i32 %v543, %v544
  %v546 = add i32 1, 0
  %v547 = add nsw i32 %v545, %v546
  %v548 = bitcast i32 %v547 to i32
  %v549 = getelementptr inbounds i8, ptr %v542, i32 %v548
  %v550 = load i8, ptr %v549, align 1
  %v551 = sext i8 %v539 to i32
  %v552 = sext i8 %v550 to i32
  %v553 = icmp eq i32 %v551, %v552
  store i1 %v553, ptr %v530, align 1
  br label %bb9
bb9:
  %v554 = load i1, ptr %v530, align 1
  store i1 %v554, ptr %v555, align 1
  br i1 %v554, label %bb10, label %bb11
bb10:
  %v556 = load ptr, ptr %v508, align 8
  %v557 = getelementptr inbounds %t26, ptr %v556, i32 0, i32 2
  %v558 = getelementptr inbounds [9 x i8], ptr %v557, i64 0, i64 0
  %v559 = load i32, ptr %v514, align 4
  %v560 = add i32 3, 0
  %v561 = mul nsw i32 %v559, %v560
  %v562 = bitcast i32 %v561 to i32
  %v563 = getelementptr inbounds i8, ptr %v558, i32 %v562
  %v564 = load i8, ptr %v563, align 1
  %v565 = load ptr, ptr %v508, align 8
  %v566 = getelementptr inbounds %t26, ptr %v565, i32 0, i32 2
  %v567 = getelementptr inbounds [9 x i8], ptr %v566, i64 0, i64 0
  %v568 = load i32, ptr %v514, align 4
  %v569 = add i32 3, 0
  %v570 = mul nsw i32 %v568, %v569
  %v571 = add i32 2, 0
  %v572 = add nsw i32 %v570, %v571
  %v573 = bitcast i32 %v572 to i32
  %v574 = getelementptr inbounds i8, ptr %v567, i32 %v573
  %v575 = load i8, ptr %v574, align 1
  %v576 = sext i8 %v564 to i32
  %v577 = sext i8 %v575 to i32
  %v578 = icmp eq i32 %v576, %v577
  store i1 %v578, ptr %v555, align 1
  br label %bb11
bb11:
  %v579 = load i1, ptr %v555, align 1
  br i1 %v579, label %bb12, label %bb13
bb12:
  %v580 = load ptr, ptr %v508, align 8
  %v581 = getelementptr inbounds %t26, ptr %v580, i32 0, i32 2
  %v582 = getelementptr inbounds [9 x i8], ptr %v581, i64 0, i64 0
  %v583 = load i32, ptr %v514, align 4
  %v584 = add i32 3, 0
  %v585 = mul nsw i32 %v583, %v584
  %v586 = bitcast i32 %v585 to i32
  %v587 = getelementptr inbounds i8, ptr %v582, i32 %v586
  %v588 = load i8, ptr %v587, align 1
  store i8 %v588, ptr %v512, align 1
  br label %bb14
bb13:
  br label %bb14
bb14:
  br label %bb6
bb15:
  %v661 = load i32, ptr %v595, align 4
  %v662 = add i32 3, 0
  %v663 = icmp slt i32 %v661, %v662
  br i1 %v663, label %bb16, label %bb18
bb16:
  %v597 = load ptr, ptr %v508, align 8
  %v598 = getelementptr inbounds %t26, ptr %v597, i32 0, i32 2
  %v599 = getelementptr inbounds [9 x i8], ptr %v598, i64 0, i64 0
  %v600 = load i32, ptr %v595, align 4
  %v601 = bitcast i32 %v600 to i32
  %v602 = getelementptr inbounds i8, ptr %v599, i32 %v601
  %v603 = load i8, ptr %v602, align 1
  %v604 = add i8 32, 0
  %v605 = sext i8 %v603 to i32
  %v606 = sext i8 %v604 to i32
  %v607 = icmp eq i32 %v605, %v606
  %v608 = icmp eq i1 %v607, false
  store i1 %v608, ptr %v609, align 1
  br i1 %v608, label %bb19, label %bb20
bb17:
  %v658 = load i32, ptr %v595, align 4
  %v659 = add i32 1, 0
  %v660 = add nsw i32 %v658, %v659
  store i32 %v660, ptr %v595, align 4
  br label %bb15
bb18:
  %v664 = load ptr, ptr %v508, align 8
  %v665 = getelementptr inbounds %t26, ptr %v664, i32 0, i32 2
  %v666 = getelementptr inbounds [9 x i8], ptr %v665, i64 0, i64 0
  %v667 = add i32 0, 0
  %v668 = bitcast i32 %v667 to i32
  %v669 = getelementptr inbounds i8, ptr %v666, i32 %v668
  %v670 = load i8, ptr %v669, align 1
  %v671 = add i8 32, 0
  %v672 = sext i8 %v670 to i32
  %v673 = sext i8 %v671 to i32
  %v674 = icmp eq i32 %v672, %v673
  %v675 = icmp eq i1 %v674, false
  store i1 %v675, ptr %v676, align 1
  br i1 %v675, label %bb26, label %bb27
bb19:
  %v610 = load ptr, ptr %v508, align 8
  %v611 = getelementptr inbounds %t26, ptr %v610, i32 0, i32 2
  %v612 = getelementptr inbounds [9 x i8], ptr %v611, i64 0, i64 0
  %v613 = load i32, ptr %v595, align 4
  %v614 = bitcast i32 %v613 to i32
  %v615 = getelementptr inbounds i8, ptr %v612, i32 %v614
  %v616 = load i8, ptr %v615, align 1
  %v617 = load ptr, ptr %v508, align 8
  %v618 = getelementptr inbounds %t26, ptr %v617, i32 0, i32 2
  %v619 = getelementptr inbounds [9 x i8], ptr %v618, i64 0, i64 0
  %v620 = load i32, ptr %v595, align 4
  %v621 = add i32 3, 0
  %v622 = add nsw i32 %v620, %v621
  %v623 = bitcast i32 %v622 to i32
  %v624 = getelementptr inbounds i8, ptr %v619, i32 %v623
  %v625 = load i8, ptr %v624, align 1
  %v626 = sext i8 %v616 to i32
  %v627 = sext i8 %v625 to i32
  %v628 = icmp eq i32 %v626, %v627
  store i1 %v628, ptr %v609, align 1
  br label %bb20
bb20:
  %v629 = load i1, ptr %v609, align 1
  store i1 %v629, ptr %v630, align 1
  br i1 %v629, label %bb21, label %bb22
bb21:
  %v631 = load ptr, ptr %v508, align 8
  %v632 = getelementptr inbounds %t26, ptr %v631, i32 0, i32 2
  %v633 = getelementptr inbounds [9 x i8], ptr %v632, i64 0, i64 0
  %v634 = load i32, ptr %v595, align 4
  %v635 = bitcast i32 %v634 to i32
  %v636 = getelementptr inbounds i8, ptr %v633, i32 %v635
  %v637 = load i8, ptr %v636, align 1
  %v638 = load ptr, ptr %v508, align 8
  %v639 = getelementptr inbounds %t26, ptr %v638, i32 0, i32 2
  %v640 = getelementptr inbounds [9 x i8], ptr %v639, i64 0, i64 0
  %v641 = load i32, ptr %v595, align 4
  %v642 = add i32 6, 0
  %v643 = add nsw i32 %v641, %v642
  %v644 = bitcast i32 %v643 to i32
  %v645 = getelementptr inbounds i8, ptr %v640, i32 %v644
  %v646 = load i8, ptr %v645, align 1
  %v647 = sext i8 %v637 to i32
  %v648 = sext i8 %v646 to i32
  %v649 = icmp eq i32 %v647, %v648
  store i1 %v649, ptr %v630, align 1
  br label %bb22
bb22:
  %v650 = load i1, ptr %v630, align 1
  br i1 %v650, label %bb23, label %bb24
bb23:
  %v651 = load ptr, ptr %v508, align 8
  %v652 = getelementptr inbounds %t26, ptr %v651, i32 0, i32 2
  %v653 = getelementptr inbounds [9 x i8], ptr %v652, i64 0, i64 0
  %v654 = load i32, ptr %v595, align 4
  %v655 = bitcast i32 %v654 to i32
  %v656 = getelementptr inbounds i8, ptr %v653, i32 %v655
  %v657 = load i8, ptr %v656, align 1
  store i8 %v657, ptr %v512, align 1
  br label %bb25
bb24:
  br label %bb25
bb25:
  br label %bb17
bb26:
  %v677 = load ptr, ptr %v508, align 8
  %v678 = getelementptr inbounds %t26, ptr %v677, i32 0, i32 2
  %v679 = getelementptr inbounds [9 x i8], ptr %v678, i64 0, i64 0
  %v680 = add i32 0, 0
  %v681 = bitcast i32 %v680 to i32
  %v682 = getelementptr inbounds i8, ptr %v679, i32 %v681
  %v683 = load i8, ptr %v682, align 1
  %v684 = load ptr, ptr %v508, align 8
  %v685 = getelementptr inbounds %t26, ptr %v684, i32 0, i32 2
  %v686 = getelementptr inbounds [9 x i8], ptr %v685, i64 0, i64 0
  %v687 = add i32 4, 0
  %v688 = bitcast i32 %v687 to i32
  %v689 = getelementptr inbounds i8, ptr %v686, i32 %v688
  %v690 = load i8, ptr %v689, align 1
  %v691 = sext i8 %v683 to i32
  %v692 = sext i8 %v690 to i32
  %v693 = icmp eq i32 %v691, %v692
  store i1 %v693, ptr %v676, align 1
  br label %bb27
bb27:
  %v694 = load i1, ptr %v676, align 1
  store i1 %v694, ptr %v695, align 1
  br i1 %v694, label %bb28, label %bb29
bb28:
  %v696 = load ptr, ptr %v508, align 8
  %v697 = getelementptr inbounds %t26, ptr %v696, i32 0, i32 2
  %v698 = getelementptr inbounds [9 x i8], ptr %v697, i64 0, i64 0
  %v699 = add i32 0, 0
  %v700 = bitcast i32 %v699 to i32
  %v701 = getelementptr inbounds i8, ptr %v698, i32 %v700
  %v702 = load i8, ptr %v701, align 1
  %v703 = load ptr, ptr %v508, align 8
  %v704 = getelementptr inbounds %t26, ptr %v703, i32 0, i32 2
  %v705 = getelementptr inbounds [9 x i8], ptr %v704, i64 0, i64 0
  %v706 = add i32 8, 0
  %v707 = bitcast i32 %v706 to i32
  %v708 = getelementptr inbounds i8, ptr %v705, i32 %v707
  %v709 = load i8, ptr %v708, align 1
  %v710 = sext i8 %v702 to i32
  %v711 = sext i8 %v709 to i32
  %v712 = icmp eq i32 %v710, %v711
  store i1 %v712, ptr %v695, align 1
  br label %bb29
bb29:
  %v713 = load i1, ptr %v695, align 1
  br i1 %v713, label %bb30, label %bb31
bb30:
  %v714 = load ptr, ptr %v508, align 8
  %v715 = getelementptr inbounds %t26, ptr %v714, i32 0, i32 2
  %v716 = getelementptr inbounds [9 x i8], ptr %v715, i64 0, i64 0
  %v717 = add i32 0, 0
  %v718 = bitcast i32 %v717 to i32
  %v719 = getelementptr inbounds i8, ptr %v716, i32 %v718
  %v720 = load i8, ptr %v719, align 1
  store i8 %v720, ptr %v512, align 1
  br label %bb32
bb31:
  br label %bb32
bb32:
  %v721 = load ptr, ptr %v508, align 8
  %v722 = getelementptr inbounds %t26, ptr %v721, i32 0, i32 2
  %v723 = getelementptr inbounds [9 x i8], ptr %v722, i64 0, i64 0
  %v724 = add i32 2, 0
  %v725 = bitcast i32 %v724 to i32
  %v726 = getelementptr inbounds i8, ptr %v723, i32 %v725
  %v727 = load i8, ptr %v726, align 1
  %v728 = add i8 32, 0
  %v729 = sext i8 %v727 to i32
  %v730 = sext i8 %v728 to i32
  %v731 = icmp eq i32 %v729, %v730
  %v732 = icmp eq i1 %v731, false
  store i1 %v732, ptr %v733, align 1
  br i1 %v732, label %bb33, label %bb34
bb33:
  %v734 = load ptr, ptr %v508, align 8
  %v735 = getelementptr inbounds %t26, ptr %v734, i32 0, i32 2
  %v736 = getelementptr inbounds [9 x i8], ptr %v735, i64 0, i64 0
  %v737 = add i32 2, 0
  %v738 = bitcast i32 %v737 to i32
  %v739 = getelementptr inbounds i8, ptr %v736, i32 %v738
  %v740 = load i8, ptr %v739, align 1
  %v741 = load ptr, ptr %v508, align 8
  %v742 = getelementptr inbounds %t26, ptr %v741, i32 0, i32 2
  %v743 = getelementptr inbounds [9 x i8], ptr %v742, i64 0, i64 0
  %v744 = add i32 4, 0
  %v745 = bitcast i32 %v744 to i32
  %v746 = getelementptr inbounds i8, ptr %v743, i32 %v745
  %v747 = load i8, ptr %v746, align 1
  %v748 = sext i8 %v740 to i32
  %v749 = sext i8 %v747 to i32
  %v750 = icmp eq i32 %v748, %v749
  store i1 %v750, ptr %v733, align 1
  br label %bb34
bb34:
  %v751 = load i1, ptr %v733, align 1
  store i1 %v751, ptr %v752, align 1
  br i1 %v751, label %bb35, label %bb36
bb35:
  %v753 = load ptr, ptr %v508, align 8
  %v754 = getelementptr inbounds %t26, ptr %v753, i32 0, i32 2
  %v755 = getelementptr inbounds [9 x i8], ptr %v754, i64 0, i64 0
  %v756 = add i32 2, 0
  %v757 = bitcast i32 %v756 to i32
  %v758 = getelementptr inbounds i8, ptr %v755, i32 %v757
  %v759 = load i8, ptr %v758, align 1
  %v760 = load ptr, ptr %v508, align 8
  %v761 = getelementptr inbounds %t26, ptr %v760, i32 0, i32 2
  %v762 = getelementptr inbounds [9 x i8], ptr %v761, i64 0, i64 0
  %v763 = add i32 6, 0
  %v764 = bitcast i32 %v763 to i32
  %v765 = getelementptr inbounds i8, ptr %v762, i32 %v764
  %v766 = load i8, ptr %v765, align 1
  %v767 = sext i8 %v759 to i32
  %v768 = sext i8 %v766 to i32
  %v769 = icmp eq i32 %v767, %v768
  store i1 %v769, ptr %v752, align 1
  br label %bb36
bb36:
  %v770 = load i1, ptr %v752, align 1
  br i1 %v770, label %bb37, label %bb38
bb37:
  %v771 = load ptr, ptr %v508, align 8
  %v772 = getelementptr inbounds %t26, ptr %v771, i32 0, i32 2
  %v773 = getelementptr inbounds [9 x i8], ptr %v772, i64 0, i64 0
  %v774 = add i32 2, 0
  %v775 = bitcast i32 %v774 to i32
  %v776 = getelementptr inbounds i8, ptr %v773, i32 %v775
  %v777 = load i8, ptr %v776, align 1
  store i8 %v777, ptr %v512, align 1
  br label %bb39
bb38:
  br label %bb39
bb39:
  %v778 = load i8, ptr %v512, align 1
  %v779 = add i8 32, 0
  %v780 = sext i8 %v778 to i32
  %v781 = sext i8 %v779 to i32
  %v782 = icmp eq i32 %v780, %v781
  %v783 = icmp eq i1 %v782, false
  br i1 %v783, label %bb40, label %bb41
bb40:
  %v784 = load ptr, ptr %v508, align 8
  %v785 = getelementptr inbounds %t26, ptr %v784, i32 0, i32 7
  %v786 = load i8, ptr %v512, align 1
  store i8 %v786, ptr %v785, align 1
  %v787 = load ptr, ptr %v508, align 8
  %v788 = getelementptr inbounds %t26, ptr %v787, i32 0, i32 6
  %v789 = add i32 1, 0
  %v790 = icmp ne i32 %v789, 0
  store i1 %v790, ptr %v788, align 1
  %v791 = load ptr, ptr %v508, align 8
  %v792 = getelementptr inbounds %t26, ptr %v791, i32 0, i32 7
  %v793 = load i8, ptr %v792, align 1
  %bc0.slot = getelementptr i8, ptr %v507, i64 16
  %bc0.invoke = load ptr, ptr %bc0.slot
  call void %bc0.invoke(ptr %v507, i8 %v793)
  ret void
bb41:
  br label %bb42
bb42:
  %v795 = add i32 1, 0
  %v796 = icmp ne i32 %v795, 0
  store i1 %v796, ptr %v794, align 1
  %v798 = add i32 0, 0
  store i32 %v798, ptr %v797, align 4
  br label %bb43
bb43:
  %v815 = load i32, ptr %v797, align 4
  %v816 = add i32 9, 0
  %v817 = icmp slt i32 %v815, %v816
  br i1 %v817, label %bb44, label %bb46
bb44:
  %v799 = load ptr, ptr %v508, align 8
  %v800 = getelementptr inbounds %t26, ptr %v799, i32 0, i32 2
  %v801 = getelementptr inbounds [9 x i8], ptr %v800, i64 0, i64 0
  %v802 = load i32, ptr %v797, align 4
  %v803 = bitcast i32 %v802 to i32
  %v804 = getelementptr inbounds i8, ptr %v801, i32 %v803
  %v805 = load i8, ptr %v804, align 1
  %v806 = add i8 32, 0
  %v807 = sext i8 %v805 to i32
  %v808 = sext i8 %v806 to i32
  %v809 = icmp eq i32 %v807, %v808
  br i1 %v809, label %bb47, label %bb48
bb45:
  %v812 = load i32, ptr %v797, align 4
  %v813 = add i32 1, 0
  %v814 = add nsw i32 %v812, %v813
  store i32 %v814, ptr %v797, align 4
  br label %bb43
bb46:
  %v818 = load i1, ptr %v794, align 1
  br i1 %v818, label %bb50, label %bb51
bb47:
  %v810 = add i32 0, 0
  %v811 = icmp ne i32 %v810, 0
  store i1 %v811, ptr %v794, align 1
  br label %bb46
bb48:
  br label %bb49
bb49:
  br label %bb45
bb50:
  %v819 = load ptr, ptr %v508, align 8
  %v820 = getelementptr inbounds %t26, ptr %v819, i32 0, i32 7
  %v821 = add i32 68, 0
  %v822 = trunc i32 %v821 to i8
  store i8 %v822, ptr %v820, align 1
  %v823 = load ptr, ptr %v508, align 8
  %v824 = getelementptr inbounds %t26, ptr %v823, i32 0, i32 6
  %v825 = add i32 1, 0
  %v826 = icmp ne i32 %v825, 0
  store i1 %v826, ptr %v824, align 1
  %v827 = load ptr, ptr %v508, align 8
  %v828 = getelementptr inbounds %t26, ptr %v827, i32 0, i32 7
  %v829 = load i8, ptr %v828, align 1
  %bc1.slot = getelementptr i8, ptr %v507, i64 16
  %bc1.invoke = load ptr, ptr %bc1.slot
  call void %bc1.invoke(ptr %v507, i8 %v829)
  br label %bb52
bb51:
  br label %bb52
bb52:
  ret void
}

define weak void @"CL_TicTacToeEngine$IM_render$A_0"(ptr %v830, [2 x i64] %a831) {
bb0:
  %v832 = alloca ptr
  %v843 = alloca i32
  %v847 = alloca i32
  %v849 = alloca i8
  %v866 = alloca i1
  %sp831 = alloca [2 x i64], align 8
  store [2 x i64] %a831, ptr %sp831, align 8
  %v831 = load %t22, ptr %sp831, align 8
  store ptr %v830, ptr %v832, align 8
  %v833 = getelementptr inbounds [4 x i8], ptr @.g31, i64 0, i64 0
  %v834 = call i32 (ptr, ...) @printf(ptr %v833)
  %v835 = getelementptr inbounds [53 x i8], ptr @.g24, i64 0, i64 0
  %v836 = call i32 (ptr, ...) @printf(ptr %v835)
  %v837 = getelementptr inbounds [63 x i8], ptr @.g32, i64 0, i64 0
  %v838 = call i32 (ptr, ...) @printf(ptr %v837)
  %v839 = getelementptr inbounds [53 x i8], ptr @.g24, i64 0, i64 0
  %v840 = call i32 (ptr, ...) @printf(ptr %v839)
  %v841 = getelementptr inbounds [72 x i8], ptr @.g33, i64 0, i64 0
  %v842 = call i32 (ptr, ...) @printf(ptr %v841)
  %v844 = add i32 0, 0
  store i32 %v844, ptr %v843, align 4
  br label %bb1
bb1:
  %v918 = load i32, ptr %v843, align 4
  %v919 = add i32 3, 0
  %v920 = icmp slt i32 %v918, %v919
  br i1 %v920, label %bb2, label %bb4
bb2:
  %v845 = getelementptr inbounds [18 x i8], ptr @.g34, i64 0, i64 0
  %v846 = call i32 (ptr, ...) @printf(ptr %v845)
  %v848 = add i32 0, 0
  store i32 %v848, ptr %v847, align 4
  br label %bb5
bb3:
  %v915 = load i32, ptr %v843, align 4
  %v916 = add i32 1, 0
  %v917 = add nsw i32 %v915, %v916
  store i32 %v917, ptr %v843, align 4
  br label %bb1
bb4:
  %v921 = getelementptr inbounds [54 x i8], ptr @.g41, i64 0, i64 0
  %v922 = call i32 (ptr, ...) @printf(ptr %v921)
  %v923 = load ptr, ptr %v832, align 8
  %v924 = getelementptr inbounds %t26, ptr %v923, i32 0, i32 6
  %v925 = load i1, ptr %v924, align 1
  %v926 = icmp eq i1 %v925, false
  br i1 %v926, label %bb26, label %bb27
bb5:
  %v905 = load i32, ptr %v847, align 4
  %v906 = add i32 3, 0
  %v907 = icmp slt i32 %v905, %v906
  br i1 %v907, label %bb6, label %bb8
bb6:
  %v850 = load ptr, ptr %v832, align 8
  %v851 = getelementptr inbounds %t26, ptr %v850, i32 0, i32 2
  %v852 = getelementptr inbounds [9 x i8], ptr %v851, i64 0, i64 0
  %v853 = load i32, ptr %v843, align 4
  %v854 = add i32 3, 0
  %v855 = mul nsw i32 %v853, %v854
  %v856 = load i32, ptr %v847, align 4
  %v857 = add nsw i32 %v855, %v856
  %v858 = bitcast i32 %v857 to i32
  %v859 = getelementptr inbounds i8, ptr %v852, i32 %v858
  %v860 = load i8, ptr %v859, align 1
  store i8 %v860, ptr %v849, align 1
  %v861 = load i32, ptr %v843, align 4
  %v862 = load ptr, ptr %v832, align 8
  %v863 = getelementptr inbounds %t26, ptr %v862, i32 0, i32 4
  %v864 = load i32, ptr %v863, align 1
  %v865 = icmp eq i32 %v861, %v864
  store i1 %v865, ptr %v866, align 1
  br i1 %v865, label %bb9, label %bb10
bb7:
  %v902 = load i32, ptr %v847, align 4
  %v903 = add i32 1, 0
  %v904 = add nsw i32 %v902, %v903
  store i32 %v904, ptr %v847, align 4
  br label %bb5
bb8:
  %v908 = getelementptr inbounds [2 x i8], ptr @.g39, i64 0, i64 0
  %v909 = call i32 (ptr, ...) @printf(ptr %v908)
  %v910 = load i32, ptr %v843, align 4
  %v911 = add i32 2, 0
  %v912 = icmp slt i32 %v910, %v911
  br i1 %v912, label %bb23, label %bb24
bb9:
  %v867 = load i32, ptr %v847, align 4
  %v868 = load ptr, ptr %v832, align 8
  %v869 = getelementptr inbounds %t26, ptr %v868, i32 0, i32 3
  %v870 = load i32, ptr %v869, align 1
  %v871 = icmp eq i32 %v867, %v870
  store i1 %v871, ptr %v866, align 1
  br label %bb10
bb10:
  %v872 = load i1, ptr %v866, align 1
  br i1 %v872, label %bb11, label %bb12
bb11:
  %v873 = load i8, ptr %v849, align 1
  %v874 = add i8 32, 0
  %v875 = sext i8 %v873 to i32
  %v876 = sext i8 %v874 to i32
  %v877 = icmp eq i32 %v875, %v876
  br i1 %v877, label %bb13, label %bb14
bb12:
  %v886 = load i8, ptr %v849, align 1
  %v887 = add i8 32, 0
  %v888 = sext i8 %v886 to i32
  %v889 = sext i8 %v887 to i32
  %v890 = icmp eq i32 %v888, %v889
  br i1 %v890, label %bb16, label %bb17
bb13:
  %v878 = getelementptr inbounds [5 x i8], ptr @.g35, i64 0, i64 0
  %v879 = add i8 95, 0
  %v880 = sext i8 %v879 to i32
  %v881 = call i32 (ptr, ...) @printf(ptr %v878, i32 %v880)
  br label %bb15
bb14:
  %v882 = getelementptr inbounds [5 x i8], ptr @.g35, i64 0, i64 0
  %v883 = load i8, ptr %v849, align 1
  %v884 = sext i8 %v883 to i32
  %v885 = call i32 (ptr, ...) @printf(ptr %v882, i32 %v884)
  br label %bb15
bb15:
  br label %bb19
bb16:
  %v891 = getelementptr inbounds [4 x i8], ptr @.g36, i64 0, i64 0
  %v892 = call i32 (ptr, ...) @printf(ptr %v891)
  br label %bb18
bb17:
  %v893 = getelementptr inbounds [5 x i8], ptr @.g37, i64 0, i64 0
  %v894 = load i8, ptr %v849, align 1
  %v895 = sext i8 %v894 to i32
  %v896 = call i32 (ptr, ...) @printf(ptr %v893, i32 %v895)
  br label %bb18
bb18:
  br label %bb19
bb19:
  %v897 = load i32, ptr %v847, align 4
  %v898 = add i32 2, 0
  %v899 = icmp slt i32 %v897, %v898
  br i1 %v899, label %bb20, label %bb21
bb20:
  %v900 = getelementptr inbounds [2 x i8], ptr @.g38, i64 0, i64 0
  %v901 = call i32 (ptr, ...) @printf(ptr %v900)
  br label %bb22
bb21:
  br label %bb22
bb22:
  br label %bb7
bb23:
  %v913 = getelementptr inbounds [30 x i8], ptr @.g40, i64 0, i64 0
  %v914 = call i32 (ptr, ...) @printf(ptr %v913)
  br label %bb25
bb24:
  br label %bb25
bb25:
  br label %bb3
bb26:
  %v927 = getelementptr inbounds [61 x i8], ptr @.g42, i64 0, i64 0
  %v928 = load ptr, ptr %v832, align 8
  %v929 = getelementptr inbounds %t26, ptr %v928, i32 0, i32 5
  %v930 = load i8, ptr %v929, align 1
  %v931 = sext i8 %v930 to i32
  %v932 = call i32 (ptr, ...) @printf(ptr %v927, i32 %v931)
  br label %bb31
bb27:
  %v933 = load ptr, ptr %v832, align 8
  %v934 = getelementptr inbounds %t26, ptr %v933, i32 0, i32 7
  %v935 = load i8, ptr %v934, align 1
  %v936 = add i8 68, 0
  %v937 = sext i8 %v935 to i32
  %v938 = sext i8 %v936 to i32
  %v939 = icmp eq i32 %v937, %v938
  br i1 %v939, label %bb28, label %bb29
bb28:
  %v940 = getelementptr inbounds [75 x i8], ptr @.g43, i64 0, i64 0
  %v941 = call i32 (ptr, ...) @printf(ptr %v940)
  br label %bb30
bb29:
  %v942 = getelementptr inbounds [76 x i8], ptr @.g44, i64 0, i64 0
  %v943 = load ptr, ptr %v832, align 8
  %v944 = getelementptr inbounds %t26, ptr %v943, i32 0, i32 7
  %v945 = load i8, ptr %v944, align 1
  %v946 = sext i8 %v945 to i32
  %v947 = call i32 (ptr, ...) @printf(ptr %v942, i32 %v946)
  br label %bb30
bb30:
  br label %bb31
bb31:
  %v948 = getelementptr inbounds [24 x i8], ptr @.g45, i64 0, i64 0
  %v949 = load ptr, ptr %v832, align 8
  %v950 = getelementptr inbounds %t26, ptr %v949, i32 0, i32 8
  %v951 = getelementptr inbounds [64 x i8], ptr %v950, i64 0, i64 0
  %v952 = call i32 (ptr, ...) @printf(ptr %v948, ptr %v951)
  %v953 = getelementptr inbounds [53 x i8], ptr @.g24, i64 0, i64 0
  %v954 = call i32 (ptr, ...) @printf(ptr %v953)
  ret void
}

define internal void @disableRawMode() {
bb0:
  %v0 = add i32 0, 0
  %v1 = add i32 2, 0
  %v2 = getelementptr inbounds %t36, ptr @orig_termios, i32 0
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
  %v14 = alloca %t36
  %v9 = add i32 0, 0
  %v10 = getelementptr inbounds %t36, ptr @orig_termios, i32 0
  %v11 = call i32 @tcgetattr(i32 %v9, ptr %v10)
  %v13 = call i32 @atexit(ptr @disableRawMode)
  %v15 = getelementptr inbounds %t36, ptr @orig_termios, i32 0
  %v16 = load %t36, ptr %v15, align 8
  store %t36 %v16, ptr %v14, align 8
  %v17 = getelementptr inbounds %t36, ptr %v14, i32 0, i32 3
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
  %v33 = alloca %t52
  %v39 = alloca %t57
  %v34 = getelementptr inbounds %t52, ptr %v33, i32 0, i32 0
  %v35 = add i32 0, 0
  %v36 = sext i32 %v35 to i64
  store i64 %v36, ptr %v34, align 8
  %v37 = getelementptr inbounds %t52, ptr %v33, i32 0, i32 1
  %v38 = add i32 100000, 0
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
  %v85 = inttoptr i64 0 to ptr
  %v86 = inttoptr i64 0 to ptr
  %v87 = call i32 @select(i32 %v84, ptr %v39, ptr %v85, ptr %v86, ptr %v33)
  ret i32 %v87
}

define i32 @main() {
bb0:
  %v94 = alloca ptr
  %v100 = alloca ptr
  %v117 = alloca i32
  %v119 = alloca i32
  %v121 = alloca ptr
  %v142 = alloca %t73
  %v222 = alloca i1
  %v172 = alloca i8
  %v186 = alloca i1
  %ca0.20.a1 = alloca [2 x i64], align 8
  %ca1.10.a1 = alloca [2 x i64], align 8
  %ca8.10.a1 = alloca [2 x i64], align 8
  %ca20.11.a1 = alloca [2 x i64], align 8
  %ca25.11.a1 = alloca [2 x i64], align 8
  %ca28.10.a1 = alloca [2 x i64], align 8
  %ca31.10.a1 = alloca [2 x i64], align 8
  %ca36.10.a1 = alloca [2 x i64], align 8
  %v88 = call ptr @tuzo_autoreleasepool_push()
  %v89 = inttoptr i64 0 to ptr
  %v90 = call i64 @time(ptr %v89)
  %v91 = trunc i64 %v90 to i32
  call void @srand(i32 %v91)
  call void @enableRawMode()
  %v92 = getelementptr inbounds [8 x i8], ptr @.g4, i64 0, i64 0
  %v93 = call i32 (ptr, ...) @printf(ptr %v92)
  %v95 = getelementptr inbounds %t20, ptr @"TUZO_CLASS_$_TicTacToeEngine", i32 0
  %v96 = getelementptr inbounds %t22, ptr @__tuzo_sel_alloc, i32 0
  %v97 = load %t22, ptr %v96, align 8
  store [2 x i64] zeroinitializer, ptr %ca0.20.a1, align 8
  store %t22 %v97, ptr %ca0.20.a1, align 8
  %ca0.20.a1.v = load [2 x i64], ptr %ca0.20.a1, align 8
  %v98 = call ptr @"CL_NPObject$CM_alloc$A_0"(ptr %v95, [2 x i64] %ca0.20.a1.v)
  %v99 = bitcast ptr %v98 to ptr
  %v101 = inttoptr i64 0 to ptr
  %v102 = inttoptr i64 0 to ptr
  %v103 = icmp eq ptr %v99, %v102
  br i1 %v103, label %bb2, label %bb1
bb1:
  %v104 = getelementptr inbounds %t22, ptr @__tuzo_sel_init, i32 0
  %v105 = load %t22, ptr %v104, align 8
  %v106 = getelementptr inbounds %t26, ptr %v99, i32 0, i32 0
  %v107 = load ptr, ptr %v106, align 1
  %v108 = getelementptr inbounds %t20, ptr %v107, i32 0, i32 3
  %v109 = load ptr, ptr %v108, align 1
  %v110 = bitcast ptr %v109 to ptr
  %v111 = getelementptr inbounds %t24, ptr %v110, i32 0, i32 125
  %v112 = load ptr, ptr %v111, align 1
  %v113 = bitcast ptr %v112 to ptr
  store [2 x i64] zeroinitializer, ptr %ca1.10.a1, align 8
  store %t22 %v105, ptr %ca1.10.a1, align 8
  %ca1.10.a1.v = load [2 x i64], ptr %ca1.10.a1, align 8
  %v114 = call ptr %v113(ptr %v99, [2 x i64] %ca1.10.a1.v)
  store ptr %v114, ptr %v100, align 8
  br label %bb3
bb2:
  store ptr %v101, ptr %v100, align 8
  br label %bb3
bb3:
  %v115 = load ptr, ptr %v100, align 8
  %v116 = bitcast ptr %v115 to ptr
  store ptr %v116, ptr %v94
  %v118 = add i32 101, 0
  store i32 %v118, ptr %v117, align 4
  %v120 = add i32 500, 0
  store i32 %v120, ptr %v119, align 4
  %v140 = load i32, ptr %v117, align 4
  %v141 = load i32, ptr %v119, align 4
  %v143 = getelementptr inbounds ptr, ptr @_NSConcreteStackBlock, i32 0
  %v144 = bitcast ptr %v143 to ptr
  %v145 = getelementptr inbounds %t73, ptr %v142, i32 0, i32 0
  store ptr %v144, ptr %v145, align 8
  %v146 = getelementptr inbounds %t73, ptr %v142, i32 0, i32 1
  store i32 0, ptr %v146, align 8
  %v147 = getelementptr inbounds %t73, ptr %v142, i32 0, i32 2
  store i32 0, ptr %v147, align 4
  %v149 = bitcast ptr @__tuzo_block_invoke_0 to ptr
  %v150 = getelementptr inbounds %t73, ptr %v142, i32 0, i32 3
  store ptr %v149, ptr %v150, align 8
  %v151 = getelementptr inbounds %t72, ptr @__tuzo_block_descriptor_0, i32 0
  %v152 = bitcast ptr %v151 to ptr
  %v153 = getelementptr inbounds %t73, ptr %v142, i32 0, i32 4
  store ptr %v152, ptr %v153, align 8
  %v154 = getelementptr inbounds %t73, ptr %v142, i32 0, i32 5
  store i32 %v140, ptr %v154, align 8
  %v155 = getelementptr inbounds %t73, ptr %v142, i32 0, i32 6
  store i32 %v141, ptr %v155, align 4
  %v156 = bitcast ptr %v142 to ptr
  store ptr %v156, ptr %v121, align 8
  br label %bb4
bb4:
  %v221 = load ptr, ptr %v94, align 8
  %v223 = inttoptr i64 0 to ptr
  %v224 = icmp eq ptr %v221, %v223
  br i1 %v224, label %bb29, label %bb28
bb5:
  %v157 = load ptr, ptr %v94, align 8
  %v158 = inttoptr i64 0 to ptr
  %v159 = icmp eq ptr %v157, %v158
  br i1 %v159, label %bb9, label %bb8
bb6:
  unreachable
bb7:
  %v238 = load ptr, ptr %v94, align 8
  %v239 = inttoptr i64 0 to ptr
  %v240 = icmp eq ptr %v238, %v239
  br i1 %v240, label %bb32, label %bb31
bb8:
  %v160 = getelementptr inbounds %t22, ptr @__tuzo_sel_render, i32 0
  %v161 = load %t22, ptr %v160, align 8
  %v162 = getelementptr inbounds %t26, ptr %v157, i32 0, i32 0
  %v163 = load ptr, ptr %v162, align 1
  %v164 = getelementptr inbounds %t20, ptr %v163, i32 0, i32 3
  %v165 = load ptr, ptr %v164, align 1
  %v166 = bitcast ptr %v165 to ptr
  %v167 = getelementptr inbounds %t24, ptr %v166, i32 0, i32 334
  %v168 = load ptr, ptr %v167, align 1
  %v169 = bitcast ptr %v168 to ptr
  store [2 x i64] zeroinitializer, ptr %ca8.10.a1, align 8
  store %t22 %v161, ptr %ca8.10.a1, align 8
  %ca8.10.a1.v = load [2 x i64], ptr %ca8.10.a1, align 8
  call void %v169(ptr %v157, [2 x i64] %ca8.10.a1.v)
  br label %bb10
bb9:
  br label %bb10
bb10:
  %v170 = call i32 @kbhit()
  %v171 = icmp ne i32 %v170, 0
  br i1 %v171, label %bb11, label %bb12
bb11:
  %v173 = add i32 0, 0
  %v174 = bitcast ptr %v172 to ptr
  %v175 = add i32 1, 0
  %v176 = sext i32 %v175 to i64
  %v177 = call i64 @read(i32 %v173, ptr %v174, i64 %v176)
  %v178 = add i32 1, 0
  %v179 = sext i32 %v178 to i64
  %v180 = icmp eq i64 %v177, %v179
  br i1 %v180, label %bb13, label %bb14
bb12:
  br label %bb24
bb13:
  %v181 = load i8, ptr %v172, align 1
  %v182 = add i8 113, 0
  %v183 = sext i8 %v181 to i32
  %v184 = sext i8 %v182 to i32
  %v185 = icmp eq i32 %v183, %v184
  store i1 %v185, ptr %v186, align 1
  br i1 %v185, label %bb16, label %bb15
bb14:
  br label %bb23
bb15:
  %v187 = load i8, ptr %v172, align 1
  %v188 = add i8 81, 0
  %v189 = sext i8 %v187 to i32
  %v190 = sext i8 %v188 to i32
  %v191 = icmp eq i32 %v189, %v190
  store i1 %v191, ptr %v186, align 1
  br label %bb16
bb16:
  %v192 = load i1, ptr %v186, align 1
  br i1 %v192, label %bb17, label %bb18
bb17:
  br label %bb7
bb18:
  br label %bb19
bb19:
  %v193 = load ptr, ptr %v94, align 8
  %v194 = inttoptr i64 0 to ptr
  %v195 = icmp eq ptr %v193, %v194
  br i1 %v195, label %bb21, label %bb20
bb20:
  %v196 = getelementptr inbounds %t22, ptr @__tuzo_sel_processInfut_, i32 0
  %v197 = load %t22, ptr %v196, align 8
  %v198 = load i8, ptr %v172, align 1
  %v199 = getelementptr inbounds %t26, ptr %v193, i32 0, i32 0
  %v200 = load ptr, ptr %v199, align 1
  %v201 = getelementptr inbounds %t20, ptr %v200, i32 0, i32 3
  %v202 = load ptr, ptr %v201, align 1
  %v203 = bitcast ptr %v202 to ptr
  %v204 = getelementptr inbounds %t24, ptr %v203, i32 0, i32 333
  %v205 = load ptr, ptr %v204, align 1
  %v206 = bitcast ptr %v205 to ptr
  store [2 x i64] zeroinitializer, ptr %ca20.11.a1, align 8
  store %t22 %v197, ptr %ca20.11.a1, align 8
  %ca20.11.a1.v = load [2 x i64], ptr %ca20.11.a1, align 8
  call void %v206(ptr %v193, [2 x i64] %ca20.11.a1.v, i8 %v198)
  br label %bb22
bb21:
  br label %bb22
bb22:
  br label %bb23
bb23:
  br label %bb24
bb24:
  %v207 = load ptr, ptr %v94, align 8
  %v208 = inttoptr i64 0 to ptr
  %v209 = icmp eq ptr %v207, %v208
  br i1 %v209, label %bb26, label %bb25
bb25:
  %v210 = getelementptr inbounds %t22, ptr @__tuzo_sel_updateAndCheckWinWithBlock_, i32 0
  %v211 = load %t22, ptr %v210, align 8
  %v212 = load ptr, ptr %v121, align 8
  %v213 = getelementptr inbounds %t26, ptr %v207, i32 0, i32 0
  %v214 = load ptr, ptr %v213, align 1
  %v215 = getelementptr inbounds %t20, ptr %v214, i32 0, i32 3
  %v216 = load ptr, ptr %v215, align 1
  %v217 = bitcast ptr %v216 to ptr
  %v218 = getelementptr inbounds %t24, ptr %v217, i32 0, i32 335
  %v219 = load ptr, ptr %v218, align 1
  %v220 = bitcast ptr %v219 to ptr
  store [2 x i64] zeroinitializer, ptr %ca25.11.a1, align 8
  store %t22 %v211, ptr %ca25.11.a1, align 8
  %ca25.11.a1.v = load [2 x i64], ptr %ca25.11.a1, align 8
  call void %v220(ptr %v207, [2 x i64] %ca25.11.a1.v, ptr %v212)
  br label %bb27
bb26:
  br label %bb27
bb27:
  br label %bb4
bb28:
  %v225 = getelementptr inbounds %t22, ptr @__tuzo_sel_gameOver, i32 0
  %v226 = load %t22, ptr %v225, align 8
  %v227 = getelementptr inbounds %t26, ptr %v221, i32 0, i32 0
  %v228 = load ptr, ptr %v227, align 1
  %v229 = getelementptr inbounds %t20, ptr %v228, i32 0, i32 3
  %v230 = load ptr, ptr %v229, align 1
  %v231 = bitcast ptr %v230 to ptr
  %v232 = getelementptr inbounds %t24, ptr %v231, i32 0, i32 332
  %v233 = load ptr, ptr %v232, align 1
  %v234 = bitcast ptr %v233 to ptr
  store [2 x i64] zeroinitializer, ptr %ca28.10.a1, align 8
  store %t22 %v226, ptr %ca28.10.a1, align 8
  %ca28.10.a1.v = load [2 x i64], ptr %ca28.10.a1, align 8
  %v235 = call i1 %v234(ptr %v221, [2 x i64] %ca28.10.a1.v)
  store i1 %v235, ptr %v222, align 1
  br label %bb30
bb29:
  store i1 false, ptr %v222, align 1
  br label %bb30
bb30:
  %v236 = load i1, ptr %v222, align 1
  %v237 = icmp eq i1 %v236, false
  br i1 %v237, label %bb5, label %bb7
bb31:
  %v241 = getelementptr inbounds %t22, ptr @__tuzo_sel_render, i32 0
  %v242 = load %t22, ptr %v241, align 8
  %v243 = getelementptr inbounds %t26, ptr %v238, i32 0, i32 0
  %v244 = load ptr, ptr %v243, align 1
  %v245 = getelementptr inbounds %t20, ptr %v244, i32 0, i32 3
  %v246 = load ptr, ptr %v245, align 1
  %v247 = bitcast ptr %v246 to ptr
  %v248 = getelementptr inbounds %t24, ptr %v247, i32 0, i32 334
  %v249 = load ptr, ptr %v248, align 1
  %v250 = bitcast ptr %v249 to ptr
  store [2 x i64] zeroinitializer, ptr %ca31.10.a1, align 8
  store %t22 %v242, ptr %ca31.10.a1, align 8
  %ca31.10.a1.v = load [2 x i64], ptr %ca31.10.a1, align 8
  call void %v250(ptr %v238, [2 x i64] %ca31.10.a1.v)
  br label %bb33
bb32:
  br label %bb33
bb33:
  call void @disableRawMode()
  %v251 = getelementptr inbounds [54 x i8], ptr @.g22, i64 0, i64 0
  %v252 = call i32 (ptr, ...) @printf(ptr %v251)
  %v253 = getelementptr inbounds [53 x i8], ptr @.g23, i64 0, i64 0
  %v254 = call i32 (ptr, ...) @printf(ptr %v253)
  %v255 = getelementptr inbounds [53 x i8], ptr @.g24, i64 0, i64 0
  %v256 = call i32 (ptr, ...) @printf(ptr %v255)
  %v257 = getelementptr inbounds [84 x i8], ptr @.g25, i64 0, i64 0
  %v258 = call i32 (ptr, ...) @printf(ptr %v257)
  %v259 = getelementptr inbounds [53 x i8], ptr @.g24, i64 0, i64 0
  %v260 = call i32 (ptr, ...) @printf(ptr %v259)
  %v261 = load ptr, ptr %v94, align 8
  %v262 = inttoptr i64 0 to ptr
  %v263 = icmp eq ptr %v261, %v262
  %v264 = icmp eq i1 %v263, false
  br i1 %v264, label %bb34, label %bb35
bb34:
  %v265 = load ptr, ptr %v94, align 8
  %v266 = bitcast ptr %v265 to ptr
  %v267 = inttoptr i64 0 to ptr
  %v268 = icmp eq ptr %v266, %v267
  br i1 %v268, label %bb37, label %bb36
bb35:
  br label %bb39
bb36:
  %v269 = getelementptr inbounds %t22, ptr @__tuzo_sel_release, i32 0
  %v270 = load %t22, ptr %v269, align 8
  %v271 = getelementptr inbounds %t30, ptr %v266, i32 0, i32 0
  %v272 = load ptr, ptr %v271, align 1
  %v273 = getelementptr inbounds %t20, ptr %v272, i32 0, i32 3
  %v274 = load ptr, ptr %v273, align 1
  %v275 = bitcast ptr %v274 to ptr
  %v276 = getelementptr inbounds %t24, ptr %v275, i32 0, i32 232
  %v277 = load ptr, ptr %v276, align 1
  %v278 = bitcast ptr %v277 to ptr
  store [2 x i64] zeroinitializer, ptr %ca36.10.a1, align 8
  store %t22 %v270, ptr %ca36.10.a1, align 8
  %ca36.10.a1.v = load [2 x i64], ptr %ca36.10.a1, align 8
  call void %v278(ptr %v266, [2 x i64] %ca36.10.a1.v)
  br label %bb38
bb37:
  br label %bb38
bb38:
  br label %bb39
bb39:
  %arc.old.39.0 = load ptr, ptr %v94
  call void @tuzo_release(ptr %arc.old.39.0)
  call void @tuzo_autoreleasepool_pop(ptr %v88)
  %v279 = add i32 0, 0
  ret i32 %v279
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
  %v59 = getelementptr inbounds %t57, ptr %v44, i32 0, i32 0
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
define internal void @__tuzo_block_invoke_0(ptr %v122, i8 %v123) {
bb0:
  %v124 = add i32 68, 0
  %v125 = sext i8 %v123 to i32
  %v126 = icmp eq i32 %v125, %v124
  br i1 %v126, label %bb1, label %bb2
bb1:
  %v127 = getelementptr inbounds [80 x i8], ptr @.g10, i64 0, i64 0
  %v128 = getelementptr inbounds i8, ptr %v122, i32 32
  %v129 = bitcast ptr %v128 to ptr
  %v130 = load i32, ptr %v129, align 1
  %v131 = call i32 (ptr, ...) @printf(ptr %v127, i32 %v130)
  br label %bb3
bb2:
  %v132 = getelementptr inbounds [87 x i8], ptr @.g11, i64 0, i64 0
  %v133 = getelementptr inbounds i8, ptr %v122, i32 32
  %v134 = bitcast ptr %v133 to ptr
  %v135 = load i32, ptr %v134, align 1
  %v136 = getelementptr inbounds i8, ptr %v122, i32 36
  %v137 = bitcast ptr %v136 to ptr
  %v138 = load i32, ptr %v137, align 1
  %v139 = call i32 (ptr, ...) @printf(ptr %v132, i32 %v135, i32 %v138)
  br label %bb3
bb3:
  ret void
}

declare i64 @read(i32, ptr, i64)
declare ptr @"CL_NPObject$IM_init$A_0"(ptr, [2 x i64])
declare ptr @strcpy(ptr, ptr)
declare i32 @snprintf(ptr, i64, ptr, ...)
declare void @"CL_NPObject$IM_dealloc$A_0"(ptr, [2 x i64])
declare ptr @"CL_tuzo_root$IM_description$A_0"(ptr, [2 x i64])
declare i1 @"CL_tuzo_root$IM_isEqual$A_1"(ptr, [2 x i64], ptr)
declare i1 @"CL_tuzo_root$IM_isKindOfClass$A_1"(ptr, [2 x i64], ptr)
declare i1 @"CL_tuzo_root$IM_isKindOf$A_1"(ptr, [2 x i64], ptr)
declare void @"CL_NPObject$IM_release$A_0"(ptr, [2 x i64])
declare ptr @"CL_NPObject$IM_retain$A_0"(ptr, [2 x i64])
