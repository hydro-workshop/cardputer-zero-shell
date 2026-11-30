/* AArch64 RGB565 rectangle batches. The caller clips rectangles to 320x170.
 * x0: surface, x1: array of five uint16_t fields (x,y,width,height,color),
 * x2: number of rectangles. No libc or architecture extensions are required.
 */
.text
.p2align 2
.global cz_rects
.type cz_rects, %function
cz_rects:
    cbz x2, .Ldone
    mov w10, #640
.Lrectangle:
    ldrh w3, [x1]
    ldrh w4, [x1, #2]
    ldrh w5, [x1, #4]
    ldrh w6, [x1, #6]
    ldrh w7, [x1, #8]
    add x1, x1, #10
    madd w4, w4, w10, wzr
    add w4, w4, w3, lsl #1
    add x8, x0, w4, uxtw
    dup v0.8h, w7
.Lrow:
    mov x9, x8
    mov w4, w5
.Lblocks:
    cmp w4, #8
    b.lo .Ltail
    str q0, [x9], #16
    sub w4, w4, #8
    b .Lblocks
.Ltail:
    cbz w4, .Lnext_row
    strh w7, [x9], #2
    sub w4, w4, #1
    b .Ltail
.Lnext_row:
    add x8, x8, #640
    subs w6, w6, #1
    b.ne .Lrow
    subs x2, x2, #1
    b.ne .Lrectangle
.Ldone:
    ret
.size cz_rects, .-cz_rects
.section .note.GNU-stack,"",%progbits
