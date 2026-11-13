#ifndef TUZO_HELLO_NP_H
#define TUZO_HELLO_NP_H

#include <tuzo/object.h>

struct tuzo_NPObject_vtable;
struct tuzo_Student_vtable;

struct NPObject;
NPObject * NPObject_init(NPObject * self, SEL _cmd);
void NPObject_dealloc(NPObject * self, SEL _cmd);
struct tuzo_NPObject_vtable;
struct Student;
int Student_grade(NPObject * self, SEL _cmd);
void Student_setGrade_(NPObject * self, SEL _cmd, int value);
struct tuzo_Student_vtable;
extern NPClass tuzo_NPObject_class;
extern NPClass tuzo_Student_class;
void tuzo_init(void);

#endif /* TUZO_HELLO_NP_H */
